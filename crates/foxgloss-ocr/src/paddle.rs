use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::{
    CancellationToken, CaptureRegion, OcrDocument, OcrError, OcrOptions, OcrProvider,
    OcrUnavailableReason, check_cancel,
};

/// oar-ocr 的 PP-OCRv5 Mobile 检测模型、识别模型与字符字典。
pub const PADDLE_MODEL_FILES: [&str; 3] = [
    "pp-ocrv5_mobile_det.onnx",
    "pp-ocrv5_mobile_rec.onnx",
    "ppocrv5_dict.txt",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaddleModelStatus {
    pub model_dir: PathBuf,
    pub missing_files: Vec<&'static str>,
    pub feature_enabled: bool,
}

impl PaddleModelStatus {
    /// 只检查模型和字典文件，运行库由 is_available 检查。
    pub fn models_ready(&self) -> bool {
        self.missing_files.is_empty()
    }
}

/// 启用 `paddle-onnx` 后从 `model_dir` 加载 [PADDLE_MODEL_FILES]。
/// 运行时需 ONNX Runtime 1.18 或更新版本，可以用 `ORT_DYLIB_PATH` 指定库文件。
/// 启用 DirectML 时需使用带 DirectML 的 Windows 运行库。
#[derive(Clone)]
pub struct PaddleOcrOnnx {
    id: String,
    model_dir: PathBuf,
    use_directml: bool,
    threads: Option<usize>,
    #[cfg(feature = "paddle-onnx")]
    engine: std::sync::Arc<std::sync::Mutex<Option<oar_ocr::oarocr::OAROCR>>>,
}

impl PaddleOcrOnnx {
    pub fn new(
        id: impl Into<String>,
        model_dir: impl Into<PathBuf>,
        use_directml: bool,
        threads: Option<usize>,
    ) -> Self {
        Self {
            id: id.into(),
            model_dir: Self::resolve_model_dir(&model_dir.into()),
            use_directml,
            threads,
            #[cfg(feature = "paddle-onnx")]
            engine: Default::default(),
        }
    }

    /// 保留手工放入旧工作目录的模型，其余默认安装到稳定的用户目录。
    pub fn resolve_model_dir(dir: &Path) -> PathBuf {
        if dir == Path::new("models/pp-ocrv5")
            && let Some(base) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
            && base.is_absolute()
        {
            let local = base.join("FoxGloss").join(dir);
            if local.is_dir()
                || !PADDLE_MODEL_FILES
                    .iter()
                    .any(|file| dir.join(file).is_file())
            {
                return local;
            }
        }
        dir.to_owned()
    }

    pub fn model_status(&self) -> Result<PaddleModelStatus, OcrUnavailableReason> {
        Self::check_model_dir(&self.model_dir)
    }

    pub fn check_model_dir(dir: &Path) -> Result<PaddleModelStatus, OcrUnavailableReason> {
        let mut missing_files = Vec::new();
        for file in PADDLE_MODEL_FILES {
            let path = dir.join(file);
            match path.metadata() {
                Ok(meta) if meta.is_file() && meta.len() > 0 => (),
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(OcrUnavailableReason::MissingModel(format!(
                        "{} ({e})",
                        path.display()
                    )));
                }
                _ => missing_files.push(file),
            }
        }
        Ok(PaddleModelStatus {
            model_dir: dir.to_owned(),
            missing_files,
            feature_enabled: cfg!(feature = "paddle-onnx"),
        })
    }

    fn check_models(&self) -> Result<(), OcrUnavailableReason> {
        let status = self.model_status()?;
        if !status.models_ready() {
            return Err(OcrUnavailableReason::MissingModel(format!(
                "{} 缺少或未写完 {}",
                self.model_dir.display(),
                status.missing_files.join("、")
            )));
        }
        if self.use_directml && !cfg!(windows) {
            return Err(OcrUnavailableReason::UnsupportedPlatform);
        }
        if self.threads == Some(0) {
            return Err(OcrUnavailableReason::MissingRuntime(
                "ONNX 线程数必须大于零".into(),
            ));
        }
        Ok(())
    }

    #[cfg(not(feature = "paddle-onnx"))]
    fn unavailable(&self) -> OcrUnavailableReason {
        match self.check_models() {
            Err(reason) => reason,
            Ok(()) => OcrUnavailableReason::MissingRuntime("未启用 paddle-onnx 功能".into()),
        }
    }
}

#[async_trait]
impl OcrProvider for PaddleOcrOnnx {
    fn id(&self) -> &str {
        &self.id
    }

    fn is_available(&self) -> Result<(), OcrUnavailableReason> {
        #[cfg(feature = "paddle-onnx")]
        {
            if self.engine.try_lock().is_ok_and(|cache| cache.is_some()) {
                return Ok(());
            }
            self.session().map(drop)
        }
        #[cfg(not(feature = "paddle-onnx"))]
        Err(self.unavailable())
    }

    fn preload(&self) -> Result<(), OcrError> {
        #[cfg(feature = "paddle-onnx")]
        return self.with_engine(&CancellationToken::new(), |_| Ok(()));
        #[cfg(not(feature = "paddle-onnx"))]
        Err(self.unavailable().into())
    }

    async fn recognize(
        &self,
        region: &CaptureRegion,
        opts: &OcrOptions,
        cancel: CancellationToken,
    ) -> Result<OcrDocument, OcrError> {
        check_cancel(&cancel)?;
        #[cfg(feature = "paddle-onnx")]
        return self.infer(region, opts, cancel).await;
        #[cfg(not(feature = "paddle-onnx"))]
        {
            let _ = (region, opts);
            Err(self.unavailable().into())
        }
    }
}

#[cfg(feature = "paddle-onnx")]
mod onnx {
    use std::time::Instant;

    use image::RgbImage;
    use oar_ocr::{
        core::config::{OrtExecutionProvider, OrtSessionConfig},
        oarocr::{OAROCR, OAROCRBuilder},
    };

    use super::*;
    use crate::document::{document, from_quad, line, validate_region};

    impl PaddleOcrOnnx {
        pub(super) fn session(&self) -> Result<OrtSessionConfig, OcrUnavailableReason> {
            self.check_models()?;
            crate::install::init_runtime(&self.model_dir)
                .map_err(|e| OcrUnavailableReason::MissingRuntime(e.to_string()))?;
            let mut config = OrtSessionConfig::new();
            if let Some(threads) = self.threads {
                config = config.with_intra_threads(threads);
            }
            if self.use_directml {
                use ort::ep::ExecutionProvider;
                if matches!(ort::ep::DirectML::is_available(), Ok(false)) {
                    return Err(OcrUnavailableReason::DirectMlUnsupported);
                }
                config = config
                    .with_execution_providers(vec![OrtExecutionProvider::DirectML {
                        device_id: Some(0),
                    }])
                    .with_parallel_execution(false)
                    .with_memory_pattern(false);
                config
                    .verify_execution_providers()
                    .map_err(|e| OcrUnavailableReason::MissingRuntime(format!("DirectML ({e})")))?;
            }
            Ok(config)
        }

        // The startup task and the first screenshot can race. Initialize under
        // the inference lock so they share the same two ONNX sessions. An error
        // leaves the slot empty, allowing a retry after model installation.
        pub(super) fn with_engine<T>(
            &self,
            cancel: &CancellationToken,
            run: impl FnOnce(&OAROCR) -> Result<T, OcrError>,
        ) -> Result<T, OcrError> {
            let mut cache = self
                .engine
                .lock()
                .map_err(|_| OcrError::RecognitionFailed("PaddleOCR 实例锁已损坏".into()))?;
            check_cancel(cancel)?;
            let ocr = match cache.as_ref() {
                Some(ocr) => ocr,
                None => {
                    let config = self.session()?;
                    let [det, rec, dict] = PADDLE_MODEL_FILES.map(|f| self.model_dir.join(f));
                    let model = OAROCRBuilder::new(det, rec, dict)
                        .ort_session(config)
                        .build()
                        .map_err(|e| {
                            let mut message = format!("PP-OCRv5 模型加载失败，{e}");
                            let mut cause = std::error::Error::source(&e);
                            while let Some(error) = cause {
                                message.push_str(&format!("，{error}"));
                                cause = error.source();
                            }
                            OcrError::RecognitionFailed(message)
                        })?;
                    cache.insert(model)
                }
            };
            check_cancel(cancel)?;
            run(ocr)
        }

        pub(super) async fn infer(
            &self,
            region: &CaptureRegion,
            opts: &OcrOptions,
            cancel: CancellationToken,
        ) -> Result<OcrDocument, OcrError> {
            let start = Instant::now();
            validate_region(region)?;
            let provider = self.clone();
            let (width, height) = (region.width, region.height);
            let pixels = region.image_rgba.clone();
            let token = cancel.clone();
            let job = tokio::task::spawn_blocking(move || {
                provider.with_engine(&token, |ocr| {
                    let rgb = RgbImage::from_fn(width, height, |x, y| {
                        let i = (y as usize * width as usize + x as usize) * 4;
                        image::Rgb([pixels[i], pixels[i + 1], pixels[i + 2]])
                    });
                    let pages = ocr
                        .predict(&[rgb])
                        .map_err(|e| OcrError::RecognitionFailed(e.to_string()))?;
                    let mut lines = Vec::new();
                    for item in pages.into_iter().flat_map(|p| p.text_regions) {
                        let Some(text) = item.text else { continue };
                        let points: [_; 4] = item.bounding_box.points.try_into().map_err(|_| {
                            OcrError::RecognitionFailed("PP-OCRv5 未返回四点坐标".into())
                        })?;
                        let mut row = line(
                            lines.len(),
                            &text,
                            Some(from_quad(points.map(|p| (p.x, p.y)))),
                        );
                        row.confidence = item.confidence;
                        lines.push(row);
                    }
                    Ok::<_, OcrError>(lines)
                })
            });
            let lines = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(OcrError::Cancelled),
                result = job => result.map_err(|e| OcrError::RecognitionFailed(e.to_string()))??,
            };
            document(self.id(), lines, opts.include_bboxes, start)
        }
    }
}
