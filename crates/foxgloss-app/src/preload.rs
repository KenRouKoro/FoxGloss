use super::*;
use foxgloss_core::ocr::{OcrError, OcrProviderConfig};
use foxgloss_llm::CancellationToken;
use nsh_core::element::{SignalEquals, signal_with};

#[derive(Clone)]
pub(crate) enum State {
    Loading,
    Ready,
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
}

impl AppStore {
    /// Run against the active registry only. Draft edits and failed saves must
    /// never load models, and old workers must not publish stale status.
    pub(crate) fn preload_ocr(self) {
        let cancel = CancellationToken::new();
        self.preload.task.replace(cancel.clone()).cancel();
        let ids = self.config.with_untracked(|config| {
            config
                .ocr
                .profiles
                .iter()
                .filter(|p| {
                    p.enabled
                        && matches!(
                            p.provider,
                            OcrProviderConfig::PaddleOcrOnnx { preload: true, .. }
                        )
                })
                .map(|p| p.id.clone())
                .collect::<Vec<_>>()
        });
        let states = self.preload.states;
        states.set(ids.iter().map(|id| (id.clone(), State::Loading)).collect());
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
                        s.insert(id, state);
                    });
                }
            })
        });
    }
}
