//! 截图文字识别。所有坐标均相对于裁剪后的原图，单位为物理像素。
//!
//! 通过 [OcrRegistry::from_config] 读取配置，改动配置后重新创建注册表。
//! [OcrRegistry::recognize] 从默认源开始尝试，[OcrRegistry::recognize_with]
//! 只使用选定的源。设置页可通过 [OcrRegistry::statuses] 查询当前可用性。
//!
//! 识别方法运行在 Tokio 中，取消令牌会终止在线请求并停止切换识别源。
//! 已进入 ONNX 推理的任务会在工作线程上完成，取消后调用端无需等待结果。

mod document;
mod generic;
mod http;
#[cfg(feature = "paddle-onnx")]
mod install;
mod media;
mod oneocr;
mod paddle;
mod registry;
mod vision;

use async_trait::async_trait;
pub use foxgloss_core::{
    geometry::{BoundingBox, CaptureRegion},
    ocr::{OcrBlock, OcrDocument, OcrError, OcrLine, OcrOptions, OcrUnavailableReason},
};
pub use tokio_util::sync::CancellationToken;

pub use document::{
    cluster_lines, encode_png, merge_paragraphs, merge_paragraphs_text, merge_same_lines,
};
pub use generic::GenericHttpOcr;
#[cfg(feature = "paddle-onnx")]
pub use install::{
    PADDLE_BUNDLED, PaddleInstallError, PaddleInstallProgress, install_paddle,
    paddle_runtime_present,
};
pub use media::{
    RecognizerLanguage, WindowsMediaOcr, WordBox, available_recognizer_languages,
    try_available_recognizer_languages,
};
pub use oneocr::WindowsOneOcrProbe;
pub use paddle::{PADDLE_MODEL_FILES, PaddleModelStatus, PaddleOcrOnnx, detect_paddle_hardware};
pub use registry::{OcrRegistry, OcrSourceStatus};
pub use vision::VisionLlmOcr;

#[async_trait]
pub trait OcrProvider: Send + Sync {
    fn id(&self) -> &str;
    fn is_available(&self) -> Result<(), OcrUnavailableReason>;

    /// 在阻塞线程上预加载本地模型，不发送识别请求。
    fn preload(&self) -> Result<(), OcrError> {
        Ok(())
    }

    /// 订阅本地模型的驻留状态。订阅本身不持有模型或触发加载。
    fn model_loaded(&self) -> Option<tokio::sync::watch::Receiver<bool>> {
        None
    }

    /// 允许单次指定的语言覆盖源的默认语言。
    fn is_available_for(&self, _opts: &OcrOptions) -> Result<(), OcrUnavailableReason> {
        self.is_available()
    }

    async fn recognize(
        &self,
        region: &CaptureRegion,
        opts: &OcrOptions,
        cancel: CancellationToken,
    ) -> Result<OcrDocument, OcrError>;
}

fn check_cancel(cancel: &CancellationToken) -> Result<(), OcrError> {
    if cancel.is_cancelled() {
        return Err(OcrError::Cancelled);
    }
    Ok(())
}
