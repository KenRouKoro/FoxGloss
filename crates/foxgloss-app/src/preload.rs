use super::*;
use foxgloss_core::ocr::{OcrError, OcrProviderConfig};
use foxgloss_llm::CancellationToken;
use nsh_core::element::{SignalEquals, signal_with};

#[derive(Clone)]
pub(crate) enum State {
    Loading,
    Ready,
    Loaded,
    Released,
    Failed(OcrError),
}

#[derive(Clone, Copy)]
pub(crate) struct Preload {
    pub states: Signal<BTreeMap<String, State>>,
    task: Stored<CancellationToken>,
    queue: Stored<Arc<tokio::sync::Mutex<()>>>,
}

impl Preload {
    pub fn new() -> Self {
        let task = stored(CancellationToken::new());
        cleanup(move || {
            task.try_with(|t| t.cancel());
        });
        Self {
            states: signal_with(BTreeMap::new(), SignalEquals::Never),
            task,
            queue: stored(Arc::default()),
        }
    }

    // The receiver doesn't hold a reference to the registry or the ONNX sessions.
    async fn observe(
        self,
        id: String,
        mut loaded: tokio::sync::watch::Receiver<bool>,
        cancel: CancellationToken,
    ) {
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                result = loaded.changed() => if result.is_err() { return },
            }
            let resident = *loaded.borrow_and_update();
            self.states.update(|states| {
                // The preload job owns its success/error message. After eviction
                // the next load comes from recognition, even if preload is on.
                if !resident {
                    states.insert(id.clone(), State::Released);
                } else if !matches!(states.get(&id), Some(State::Loading | State::Ready)) {
                    states.insert(id.clone(), State::Loaded);
                }
            });
        }
    }
}

impl AppStore {
    /// Run against the active registry only. Draft edits and failed saves must
    /// never load models, and old workers must not publish stale status.
    pub(crate) fn preload_ocr(self) {
        let cancel = CancellationToken::new();
        self.preload.task.replace(cancel.clone()).cancel();
        let states = self.preload.states;
        let mut ids = Vec::new();
        let mut initial = BTreeMap::new();
        self.config.with_untracked(|config| {
            for profile in config.ocr.profiles.iter().filter(|p| p.enabled) {
                let OcrProviderConfig::PaddleOcrOnnx { preload, .. } = profile.provider else {
                    continue;
                };
                let id = profile.id.clone();
                if preload {
                    ids.push(id.clone());
                    initial.insert(id.clone(), State::Loading);
                }
                let Some(loaded) = self.engines.with(|e| e.ocr.model_loaded(&id)) else {
                    continue;
                };
                if !preload && *loaded.borrow() {
                    initial.insert(id.clone(), State::Loaded);
                }
                self.owner
                    .run(|| spawn(self.preload.observe(id, loaded, cancel.clone())));
            }
        });
        states.set(initial);
        if ids.is_empty() {
            return;
        }
        let runtime = self.runtime();
        let registry = self.engines.with(|e| Arc::downgrade(&e.ocr));
        let queue = self.preload.queue.get();
        self.owner.run(move || {
            spawn(async move {
                for id in ids {
                    // A running native load cannot be interrupted. Serialize across
                    // settings changes too, without keeping a retired registry alive.
                    let permit = queue.clone().lock_owned().await;
                    if cancel.is_cancelled() {
                        return;
                    }
                    let Some(ocr) = registry.upgrade() else {
                        return;
                    };
                    let source = id.clone();
                    let result = runtime
                        .spawn_blocking(move || {
                            let _permit = permit;
                            let result = ocr.preload(&source);
                            drop(ocr);
                            result
                        })
                        .await;
                    if cancel.is_cancelled() {
                        return;
                    }
                    let state = match result {
                        Ok(Ok(())) => State::Ready,
                        Ok(Err(e)) => State::Failed(e),
                        Err(e) => State::Failed(OcrError::RecognitionFailed(e.to_string())),
                    };
                    states.update(|s| {
                        if matches!(s.get(&id), Some(State::Loading)) {
                            s.insert(id, state);
                        }
                    });
                }
            })
        });
    }
}
