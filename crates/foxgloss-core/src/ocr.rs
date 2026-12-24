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

pub const PADDLE_DEFAULT_MODEL_DIR: &str = "models/pp-ocrv5";

fn default_paddle_model_dir() -> String {
    PADDLE_DEFAULT_MODEL_DIR.into()
}

/// PaddleOCR 性能与内存快捷预设。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaddlePreset {
    HighPerformance,
    Balanced,
    LowMemory,
}

/// 当前设备的算力与内存概况，用于计算高性能预设。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaddleHardware {
    pub cpu_cores: usize,
    pub total_ram_mib: Option<u64>,
    pub dedicated_vram_mib: Option<u64>,
}

impl PaddleHardware {
    pub fn current_cpu_only() -> Self {
        Self {
            cpu_cores: std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get),
            total_ram_mib: None,
            dedicated_vram_mib: None,
        }
    }
}

/// PaddleOCR 每个来源独立保存的资源设置。自动值随执行设备变化，手动值优先。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaddlePerformance {
    /// ONNX 算子内并行度。沿用旧配置的数字或 null。
    pub threads: Option<usize>,
    /// 每批识别的文字框数，不限制整张图的文字框总数。
    pub region_batch_size: Option<usize>,
    pub directml_memory_arena: bool,
    /// 从预加载或最近一次推理完成后开始计时。0 表示常驻。
    pub idle_timeout_secs: u32,
}

impl Default for PaddlePerformance {
    fn default() -> Self {
        Self::balanced()
    }
}

impl PaddlePerformance {
    /// 按当前 PC 的 CPU 核心、内存与独立显存计算高性能预设。
    pub fn high_performance_for(hardware: PaddleHardware, directml: bool) -> Self {
        let cores = hardware.cpu_cores.max(1);
        let (threads, region_batch_size) = if directml {
            let batch = match (hardware.dedicated_vram_mib, hardware.total_ram_mib) {
                (Some(vram), Some(ram)) if vram >= 8192 && ram >= 16384 => 32,
                (Some(vram), _) if vram >= 4096 => 16,
                (None, Some(ram)) if ram >= 16384 => 16,
                // 核显共享内存场景，高内存机器可适当提高批量。
                (Some(vram), Some(ram)) if vram < 1024 && ram >= 24576 => 16,
                _ => 12,
            };
            (None, Some(batch))
        } else {
            let threads = if cores >= 16 {
                12
            } else if cores >= 12 {
                10
            } else {
                cores.clamp(1, 8)
            };
            let batch = match (hardware.total_ram_mib, cores) {
                (Some(ram), c) if ram >= 24576 && c >= 12 => 16,
                (Some(ram), c) if ram >= 12288 && c >= 6 => 12,
                _ => 8,
            };
            (Some(threads), Some(batch))
        };
        Self {
            threads,
            region_batch_size,
            directml_memory_arena: true,
            idle_timeout_secs: 0,
        }
    }

    /// 兼顾识别速度与资源占用。
    pub const fn balanced() -> Self {
        Self {
            threads: None,
            region_batch_size: None,
            directml_memory_arena: true,
            idle_timeout_secs: 120,
        }
    }

    /// 减小批量、关闭 DirectML 缓冲池并更快释放模型。
    pub const fn low_memory() -> Self {
        Self {
            threads: Some(2),
            region_batch_size: Some(2),
            directml_memory_arena: false,
            idle_timeout_secs: 30,
        }
    }

    pub fn for_preset_on(preset: PaddlePreset, hardware: PaddleHardware, directml: bool) -> Self {
        match preset {
            PaddlePreset::HighPerformance => Self::high_performance_for(hardware, directml),
            PaddlePreset::Balanced => Self::balanced(),
            PaddlePreset::LowMemory => Self::low_memory(),
        }
    }

    pub fn preset_on(self, hardware: PaddleHardware, directml: bool) -> Option<PaddlePreset> {
        if self == Self::high_performance_for(hardware, directml) {
            Some(PaddlePreset::HighPerformance)
        } else if self == Self::balanced() {
            Some(PaddlePreset::Balanced)
        } else if self == Self::low_memory() {
            Some(PaddlePreset::LowMemory)
        } else {
            None
        }
    }

    /// 单次截屏时，过多的算子线程会增加调度开销。手工上限不随设备切换。
    pub fn threads_for(self, directml: bool) -> usize {
        self.threads.unwrap_or_else(|| {
            if directml {
                2
            } else {
                std::thread::available_parallelism().map_or(4, |n| n.get().min(8))
            }
        })
    }

    pub fn batch_size_for(self, directml: bool) -> usize {
        self.region_batch_size
            .unwrap_or(if directml { 8 } else { 4 })
    }

    pub fn validate(self) -> Result<(), &'static str> {
        if let Some(n) = self.threads
            && !(1..=256).contains(&n)
        {
            return Err("ONNX 线程数应为 1 到 256");
        }
        if let Some(n) = self.region_batch_size
            && !(1..=64).contains(&n)
        {
            return Err("每批文字框数应为 1 到 64");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OcrProviderConfig {
    WindowsMediaOcr {
        language_tag: Option<String>,
    },
    PaddleOcrOnnx {
        #[serde(default = "default_paddle_model_dir")]
        model_dir: String,
        #[serde(default)]
        use_directml: bool,
        /// 启动或保存此源后在后台创建检测和识别会话。
        #[serde(default)]
        preload: bool,
        #[serde(flatten)]
        performance: PaddlePerformance,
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
