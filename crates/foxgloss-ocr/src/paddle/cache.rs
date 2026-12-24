use std::{
    sync::{Arc, Mutex, Weak},
    thread::{self, Thread},
    time::{Duration, Instant},
};
use tokio::sync::watch;

use crate::{CancellationToken, OcrError, check_cancel};

/// Preload also runs outside a Tokio runtime. A resident model has at most one
/// sleeping worker, with no strong reference to the provider between checks.
pub(super) struct EngineCache<T> {
    entry: Mutex<Option<Resident<T>>>,
    timeout: Duration,
    loaded: watch::Sender<bool>,
}

struct Resident<T> {
    engine: T,
    finished: Instant,
    worker: Option<Thread>,
}

impl<T> Drop for Resident<T> {
    fn drop(&mut self) {
        // A settings change may retire this registry long before the deadline.
        if let Some(worker) = &self.worker {
            worker.unpark();
        }
    }
}

impl<T: Send + 'static> EngineCache<T> {
    pub fn new(timeout: Duration) -> Arc<Self> {
        Arc::new(Self {
            entry: Mutex::new(None),
            timeout,
            loaded: watch::Sender::new(false),
        })
    }

    pub fn is_loaded(&self) -> bool {
        *self.loaded.borrow()
    }

    pub fn subscribe(&self) -> watch::Receiver<bool> {
        self.loaded.subscribe()
    }

    pub fn with_engine<R>(
        self: &Arc<Self>,
        cancel: &CancellationToken,
        load: impl FnOnce() -> Result<T, OcrError>,
        run: impl FnOnce(&T) -> Result<R, OcrError>,
    ) -> Result<R, OcrError> {
        // Serialize the first screenshot with preload, inference and eviction.
        // Failed loads leave the slot empty for a retry after installation.
        let mut slot = self
            .entry
            .lock()
            .map_err(|_| OcrError::RecognitionFailed("PaddleOCR 实例锁已损坏".into()))?;
        check_cancel(cancel)?;
        let entry = match slot.as_mut() {
            Some(entry) => entry,
            None => {
                let engine = load()?;
                let timeout = self.timeout;
                let worker = if timeout.is_zero() {
                    None
                } else {
                    let cache = Arc::downgrade(self);
                    let handle = thread::Builder::new()
                        .name("paddle-idle".into())
                        .spawn(move || Self::expire(cache, timeout))
                        .map_err(|e| OcrError::RecognitionFailed(e.to_string()))?;
                    Some(handle.thread().clone())
                };
                let entry = slot.insert(Resident {
                    engine,
                    finished: Instant::now(),
                    worker,
                });
                self.loaded.send_replace(true);
                entry
            }
        };
        // A cancelled caller may already have returned while native inference
        // is still running. Count idle time from the actual return, even on error.
        let result = check_cancel(cancel).and_then(|()| run(&entry.engine));
        entry.finished = Instant::now();
        result
    }

    fn expire(cache: Weak<Self>, mut remaining: Duration) {
        loop {
            thread::park_timeout(remaining);
            let Some(cache) = cache.upgrade() else { return };
            let Ok(mut slot) = cache.entry.lock() else {
                return;
            };
            let Some(entry) = slot.as_ref() else { return };
            remaining = cache.timeout.saturating_sub(entry.finished.elapsed());
            if remaining.is_zero() {
                // Finish freeing both sessions before the next load can start.
                drop(slot.take());
                cache.loaded.send_replace(false);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn expires_after_native_work_finishes_and_reloads() {
        let timeout = Duration::from_millis(75);
        let cache = EngineCache::new(timeout);
        let mut state = cache.subscribe();
        let cancel = CancellationToken::new();
        let engine = Arc::new(42);
        let weak = Arc::downgrade(&engine);
        let finished = cache
            .with_engine(
                &cancel,
                || Ok(engine),
                |_| {
                    cancel.cancel();
                    // Simulate native inference outliving both the caller and its first deadline.
                    thread::sleep(2 * timeout);
                    assert!(cache.is_loaded());
                    Ok(Instant::now())
                },
            )
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), state.wait_for(|loaded| !*loaded))
            .await
            .unwrap()
            .unwrap();
        assert!(finished.elapsed() >= timeout);
        assert!(weak.upgrade().is_none());
        let value = cache
            .with_engine(&CancellationToken::new(), || Ok(Arc::new(43)), |v| Ok(**v))
            .unwrap();
        assert_eq!(value, 43);
        assert!(*state.borrow());
    }

    #[test]
    fn failed_loading_and_cancellation_leave_the_slot_retryable() {
        let cache = EngineCache::new(Duration::ZERO);
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(matches!(
            cache.with_engine(&cancel, || panic!(), |_| Ok(())),
            Err(OcrError::Cancelled)
        ));
        let token = CancellationToken::new();
        assert!(
            cache
                .with_engine(&token, || Err(OcrError::NoText), |_| Ok(()))
                .is_err()
        );
        assert!(!cache.is_loaded());
        cache.with_engine(&token, || Ok(42), |_| Ok(())).unwrap();
        assert!(
            cache
                .entry
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .worker
                .is_none()
        );
        assert_eq!(
            cache.with_engine(&token, || panic!(), |v| Ok(*v)).unwrap(),
            42
        );
    }

    #[test]
    fn preload_and_recognition_share_one_worker_and_retired_models_drop_immediately() {
        let cache = EngineCache::new(Duration::from_secs(3600));
        let weak = Arc::downgrade(&cache);
        let observer = cache.subscribe();
        let barrier = std::sync::Barrier::new(4);
        let ids = thread::scope(|s| {
            let jobs = (0..4)
                .map(|i| {
                    s.spawn({
                        let barrier = &barrier;
                        let cache = cache.clone();
                        move || {
                            barrier.wait();
                            let first = cache
                                .with_engine(&CancellationToken::new(), || Ok(i), |v| Ok(*v))
                                .unwrap();
                            let slot = cache.entry.lock().unwrap();
                            (first, slot.as_ref().unwrap().worker.as_ref().unwrap().id())
                        }
                    })
                })
                .collect::<Vec<_>>();
            jobs.into_iter()
                .map(|j| j.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert!(ids.iter().all(|id| *id == ids[0]));
        drop(cache);
        assert!(weak.upgrade().is_none());
        assert!(observer.has_changed().is_err());
    }
}
