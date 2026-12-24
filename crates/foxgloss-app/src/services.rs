use std::{path::PathBuf, sync::Arc};

use async_trait::async_trait;
use foxgloss_capture::{CaptureBackend, ClipboardWatcher, HotkeyBackend, SelectionBackend};
use foxgloss_core::{config::AppConfig, secrets::SecretStore};
use foxgloss_llm::{CancellationToken, LlmEngine, TranslationEngine};
use foxgloss_ocr::{CaptureRegion, OcrDocument, OcrError, OcrOptions, OcrRegistry};

pub trait Desktop: CaptureBackend + SelectionBackend + ClipboardWatcher {}
impl<T: CaptureBackend + SelectionBackend + ClipboardWatcher> Desktop for T {}

#[async_trait]
pub trait Recognizer: Send + Sync {
    /// Run on a blocking worker, after settings have been committed.
    fn preload(&self, source: &str) -> Result<(), OcrError>;

    fn model_loaded(&self, _source: &str) -> Option<tokio::sync::watch::Receiver<bool>> {
        None
    }

    async fn read(
        &self,
        source: Option<&str>,
        region: &CaptureRegion,
        cancel: CancellationToken,
    ) -> Result<OcrDocument, OcrError>;
}

#[async_trait]
impl Recognizer for OcrRegistry {
    fn preload(&self, source: &str) -> Result<(), OcrError> {
        OcrRegistry::preload(self, source)
    }

    fn model_loaded(&self, source: &str) -> Option<tokio::sync::watch::Receiver<bool>> {
        OcrRegistry::model_loaded(self, source)
    }

    async fn read(
        &self,
        source: Option<&str>,
        region: &CaptureRegion,
        cancel: CancellationToken,
    ) -> Result<OcrDocument, OcrError> {
        let options = OcrOptions::default();
        match source {
            Some(id) => self.recognize_with(id, region, &options, cancel).await,
            None => self.recognize(region, &options, cancel).await,
        }
    }
}

pub struct Engines {
    pub translator: Arc<dyn TranslationEngine>,
    pub ocr: Arc<dyn Recognizer>,
}

impl Engines {
    pub fn new(config: &AppConfig, secrets: Arc<dyn SecretStore>) -> Result<Self, OcrError> {
        Ok(Self {
            ocr: Arc::new(OcrRegistry::from_config(config, secrets.clone())?),
            translator: Arc::new(LlmEngine::new(config.clone(), secrets)),
        })
    }
}

pub type EngineFactory = Box<dyn Fn(&AppConfig, Arc<dyn SecretStore>) -> Result<Engines, OcrError>>;

#[async_trait]
pub trait ReleaseSource: Send + Sync {
    /// Public GitHub release metadata. Never send credentials or app content.
    async fn releases(&self) -> Result<Vec<u8>, String>;
}

pub struct Services {
    pub desktop: Arc<dyn Desktop>,
    pub hotkeys: Box<dyn HotkeyBackend>,
    pub secrets: Arc<dyn SecretStore>,
    pub engines: EngineFactory,
    pub releases: Arc<dyn ReleaseSource>,
    pub config_path: PathBuf,
    pub runtime: tokio::runtime::Runtime,
}
