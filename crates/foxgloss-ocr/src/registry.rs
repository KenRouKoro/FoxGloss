use std::sync::Arc;

use foxgloss_core::{
    config::{AppConfig, ModelProfile, OcrSettings},
    ocr::{OcrProfile, OcrProviderConfig},
    secrets::SecretStore,
};

use crate::{
    CancellationToken, CaptureRegion, GenericHttpOcr, OcrDocument, OcrError, OcrOptions,
    OcrProvider, OcrUnavailableReason, PaddleOcrOnnx, VisionLlmOcr, WindowsMediaOcr,
    WindowsOneOcrProbe, check_cancel,
};

#[derive(Debug)]
pub struct OcrSourceStatus {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub availability: Result<(), OcrError>,
}

struct Source {
    id: String,
    name: String,
    enabled: bool,
    // 保留配置有误的源，让设置页能显示错误，其余源仍可使用。
    provider: Result<Box<dyn OcrProvider>, String>,
}

impl Source {
    fn provider(&self) -> Result<&dyn OcrProvider, OcrError> {
        if !self.enabled {
            return Err(OcrUnavailableReason::Disabled.into());
        }
        self.provider
            .as_deref()
            .map_err(|e| OcrError::InvalidConfig(e.clone()))
    }
}

pub struct OcrRegistry {
    sources: Vec<Source>,
    chain: Vec<String>,
}

impl OcrRegistry {
    pub fn from_config(
        config: &AppConfig,
        secrets: Arc<dyn SecretStore>,
    ) -> Result<Self, OcrError> {
        Self::new(&config.ocr, &config.model_profiles, secrets)
    }

    pub fn new(
        settings: &OcrSettings,
        models: &[ModelProfile],
        secrets: Arc<dyn SecretStore>,
    ) -> Result<Self, OcrError> {
        let mut sources = Vec::with_capacity(settings.profiles.len());
        for profile in &settings.profiles {
            if sources.iter().any(|s: &Source| s.id == profile.id) {
                return Err(OcrError::InvalidConfig(format!(
                    "OCR 源 ID 重复，{}",
                    profile.id
                )));
            }
            sources.push(Source {
                id: profile.id.clone(),
                name: profile.name.clone(),
                enabled: profile.enabled,
                provider: build(profile, models, secrets.clone()),
            });
        }
        let mut chain = vec![settings.default_profile_id.clone()];
        for id in &settings.fallback_chain {
            if !chain.contains(id) {
                chain.push(id.clone());
            }
        }
        Ok(Self { sources, chain })
    }

    pub fn statuses(&self) -> Vec<OcrSourceStatus> {
        self.sources
            .iter()
            .map(|s| OcrSourceStatus {
                id: s.id.clone(),
                name: s.name.clone(),
                enabled: s.enabled,
                availability: s
                    .provider()
                    .and_then(|p| p.is_available().map_err(Into::into)),
            })
            .collect()
    }

    fn provider(&self, id: &str) -> Result<&dyn OcrProvider, OcrError> {
        self.sources
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| OcrError::InvalidConfig(format!("未配置 OCR 源 {id}")))?
            .provider()
    }

    /// 仅预加载指定的已启用源。调用方需要使用阻塞线程。
    pub fn preload(&self, id: &str) -> Result<(), OcrError> {
        self.provider(id)?.preload()
    }

    pub fn model_loaded(&self, id: &str) -> Option<tokio::sync::watch::Receiver<bool>> {
        self.provider(id).ok()?.model_loaded()
    }

    /// 仅调用指定源。
    pub async fn recognize_with(
        &self,
        id: &str,
        region: &CaptureRegion,
        opts: &OcrOptions,
        cancel: CancellationToken,
    ) -> Result<OcrDocument, OcrError> {
        check_cancel(&cancel)?;
        let provider = self.provider(id)?;
        provider.is_available_for(opts)?;
        provider.recognize(region, opts, cancel).await
    }

    /// 先尝试默认源，失败后按配置依次尝试。取消时立即停止。
    pub async fn recognize(
        &self,
        region: &CaptureRegion,
        opts: &OcrOptions,
        cancel: CancellationToken,
    ) -> Result<OcrDocument, OcrError> {
        let mut failures = Vec::new();
        for id in &self.chain {
            match self.recognize_with(id, region, opts, cancel.clone()).await {
                Ok(doc) => return Ok(doc),
                Err(OcrError::Cancelled) => return Err(OcrError::Cancelled),
                Err(error) => failures.push((id.clone(), error)),
            }
        }
        Err(OcrError::AllSourcesFailed(failures))
    }
}

fn build(
    profile: &OcrProfile,
    models: &[ModelProfile],
    secrets: Arc<dyn SecretStore>,
) -> Result<Box<dyn OcrProvider>, String> {
    let id = &profile.id;
    Ok(match &profile.provider {
        OcrProviderConfig::WindowsMediaOcr { language_tag } => {
            Box::new(WindowsMediaOcr::new(id, language_tag.clone()))
        }
        OcrProviderConfig::PaddleOcrOnnx {
            model_dir,
            use_directml,
            performance,
            ..
        } => {
            performance.validate()?;
            Box::new(PaddleOcrOnnx::with_performance(
                id,
                model_dir,
                *use_directml,
                *performance,
            ))
        }
        OcrProviderConfig::WindowsOneOcrProbe { .. } => Box::new(WindowsOneOcrProbe::new(id)),
        OcrProviderConfig::VisionLlm {
            model_profile_id,
            prompt_override,
            request_bbox_json,
        } => {
            let model = models
                .iter()
                .find(|m| &m.id == model_profile_id)
                .ok_or_else(|| format!("未找到视觉模型配置 {model_profile_id}"))?;
            Box::new(VisionLlmOcr::new(
                id,
                model,
                secrets,
                prompt_override.clone(),
                *request_bbox_json,
            )?)
        }
        config @ OcrProviderConfig::GenericHttp { .. } => {
            Box::new(GenericHttpOcr::new(id, config, secrets)?)
        }
    })
}
