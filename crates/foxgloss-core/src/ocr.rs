use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{geometry::BoundingBox, transport::HttpCompatConfig};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrLine {
    pub id: u32,
    pub text: String,
    pub confidence: Option<f32>,
    pub bbox: Option<BoundingBox>,
    pub detected_lang: Option<String>,
}

impl OcrLine {
    /// 用于翻译请求和译文回填，行号与块号可以相同。
    pub fn item_id(&self) -> String {
        format!("line:{}", self.id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrBlock {
    pub block_id: u32,
    pub text: String,
    pub line_ids: Vec<u32>,
    pub bbox: Option<BoundingBox>,
    pub reading_order: u32,
}

impl OcrBlock {
    pub fn item_id(&self) -> String {
        format!("block:{}", self.block_id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrDocument {
    pub provider_id: String,
    pub full_text: String,
    pub lines: Vec<OcrLine>,
    pub blocks: Vec<OcrBlock>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HttpOcrPayloadMode {
    Base64Json,
    MultipartForm,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OcrProviderConfig {
    WindowsMediaOcr {
        language_tag: Option<String>,
    },
    PaddleOcrOnnx {
        model_dir: String,
        use_directml: bool,
        /// 启动或保存此源后在后台创建检测和识别会话。
        #[serde(default)]
        preload: bool,
        threads: Option<usize>,
    },
    WindowsOneOcrProbe {
        max_lines: Option<u32>,
    },
    VisionLlm {
        model_profile_id: String,
        prompt_override: Option<String>,
        request_bbox_json: bool,
    },
    GenericHttp {
        endpoint: String,
        method: String,
        headers: Vec<(String, String)>,
        secret_ref: Option<String>,
        payload_mode: HttpOcrPayloadMode,
        body_template: Option<String>,
        text_json_path: String,
        bbox_json_path: Option<String>,
        #[serde(default)]
        http_compat: HttpCompatConfig,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OcrProfile {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub provider: OcrProviderConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OcrOptions {
    /// 单次识别指定的语言，留空时沿用 OCR 源设置。
    pub language_tag: Option<String>,
    pub include_bboxes: bool,
}

impl Default for OcrOptions {
    fn default() -> Self {
        Self {
            language_tag: None,
            include_bboxes: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OcrUnavailableReason {
    #[error("当前平台不支持此 OCR 源")]
    UnsupportedPlatform,
    #[error("OCR 源已停用")]
    Disabled,
    #[error("缺少 OCR 语言包 {0}")]
    MissingLanguagePack(String),
    #[error("未找到 OCR 模型 {0}")]
    MissingModel(String),
    #[error("缺少 OCR 运行库 {0}")]
    MissingRuntime(String),
    #[error(
        "当前 ONNX Runtime 不支持 DirectML。请取消 ORT_DYLIB_PATH 覆盖后重启，或关闭 DirectML。"
    )]
    DirectMlUnsupported,
    #[error("未找到密钥引用 {0}")]
    MissingSecret(String),
}

#[derive(Debug, Clone, Error)]
pub enum OcrError {
    #[error(transparent)]
    Unavailable(#[from] OcrUnavailableReason),
    #[error("OCR 配置错误，{0}")]
    InvalidConfig(String),
    #[error("OCR 请求失败，{0}")]
    RequestFailed(String),
    #[error("OCR 响应解析失败，{0}")]
    InvalidResponse(String),
    #[error("文字识别失败，{0}")]
    RecognitionFailed(String),
    #[error("所有 OCR 源均失败，{}", .0.iter().map(|(id, e)| format!("{id} ({e})")).collect::<Vec<_>>().join("、"))]
    AllSourcesFailed(Vec<(String, OcrError)>),
    #[error("未识别到文字")]
    NoText,
    #[error("已取消文字识别")]
    Cancelled,
}
