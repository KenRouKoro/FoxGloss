mod credentials;
mod keybindings;
mod windows;

use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use thiserror::Error;

use crate::{
    ocr::{OcrProfile, OcrProviderConfig, PADDLE_DEFAULT_MODEL_DIR},
    overlay::ScreenshotTranslateMode,
    reasoning::{ReasoningConfig, ReasoningMode},
    translation::{BatchPolicy, GlossaryTerm},
    transport::TransportConfig,
};

pub use keybindings::{ActionId, HotkeyError, HotkeySpec, KeyModifier, KeybindingsConfig};
pub use windows::{WindowBehaviorPolicy, WindowKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    OpenAiResponses,
    OpenAiChatCompletions,
    DeepSeek,
    Qwen,
    Gemini,
    OpenAiCompatible,
    Generic,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelProfile {
    pub id: String,
    pub name: String,
    pub provider: ProviderKind,
    pub model: String,
    /// SecretStore 中的名称。发送请求时才读取密钥。
    pub secret_ref: Option<String>,
    pub transport: TransportConfig,
    pub reasoning: ReasoningConfig,
    pub supports_vision: bool,
    pub fallback_model_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentProfile {
    pub id: String,
    pub name: String,
    pub model_profile_id: String,
    pub prompt_template: String,
    pub reasoning_override: Option<ReasoningMode>,
    pub glossary: Vec<GlossaryTerm>,
    pub batch_policy: BatchPolicy,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeAppearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeFrame {
    #[default]
    Outlined,
    Borderless,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePalette {
    #[default]
    Glacier,
    Koro,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiLanguage {
    #[default]
    System,
    ZhCn,
    En,
    Ja,
    Ko,
    KoKp,
    Ru,
}

impl UiLanguage {
    pub fn resolved(self) -> Self {
        match self {
            Self::System => Self::from_system_locale(),
            language => language,
        }
    }

    pub fn from_system_locale() -> Self {
        Self::from_locale_tag(&system_locale_tag())
    }

    pub(crate) fn from_locale_tag(tag: &str) -> Self {
        let tag = tag.trim().to_ascii_lowercase();
        let mut subtags = tag
            .split(['.', '@', ':'])
            .next()
            .unwrap_or_default()
            .split(['-', '_']);
        match subtags.next() {
            Some("zh") => Self::ZhCn,
            Some("ja") => Self::Ja,
            Some("ko") if subtags.any(|s| s == "kp") => Self::KoKp,
            Some("ko") => Self::Ko,
            Some("ru") => Self::Ru,
            _ => Self::En,
        }
    }
}

#[cfg(windows)]
fn system_locale_tag() -> String {
    use windows_sys::Win32::Globalization::{
        GetUserDefaultLocaleName, GetUserDefaultUILanguage, LCIDToLocaleName,
    };

    let mut buffer = [0u16; 85];
    // Windows lets people choose different display and regional formatting languages.
    // A LANGID with the default sort order is also an LCID.
    let mut length = unsafe {
        LCIDToLocaleName(
            u32::from(GetUserDefaultUILanguage()),
            buffer.as_mut_ptr(),
            buffer.len() as i32,
            0,
        )
    };
    if length <= 1 {
        length = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    }
    if length > 1 {
        String::from_utf16_lossy(&buffer[..length as usize - 1])
    } else {
        environment_locale_tag()
    }
}

#[cfg(not(windows))]
fn system_locale_tag() -> String {
    environment_locale_tag()
}

fn environment_locale_tag() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"]
        .into_iter()
        .find_map(|name| env::var(name).ok().filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "en-US".into())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub appearance: ThemeAppearance,
    pub frame: ThemeFrame,
    pub palette: ThemePalette,
    pub reduce_motion: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipboardWatchConfig {
    pub enabled: bool,
    pub double_copy_enabled: bool,
    pub double_copy_interval_ms: u64,
}

impl Default for ClipboardWatchConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            double_copy_enabled: false,
            double_copy_interval_ms: 400,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OcrSettings {
    pub profiles: Vec<OcrProfile>,
    pub default_profile_id: String,
    /// 不含默认源，按顺序尝试已启用且可用的源。
    pub fallback_chain: Vec<String>,
}

impl Default for OcrSettings {
    fn default() -> Self {
        let media = OcrProfile {
            id: "windows_media_ocr".into(),
            name: "Windows Media OCR".into(),
            enabled: true,
            provider: OcrProviderConfig::WindowsMediaOcr { language_tag: None },
        };
        let paddle = OcrProfile {
            id: "paddle_ocr_onnx".into(),
            name: "PaddleOCR ONNX".into(),
            enabled: true,
            provider: OcrProviderConfig::PaddleOcrOnnx {
                model_dir: PADDLE_DEFAULT_MODEL_DIR.into(),
                use_directml: false,
                preload: false,
                performance: Default::default(),
            },
        };
        Self {
            default_profile_id: media.id.clone(),
            fallback_chain: vec![paddle.id.clone()],
            profiles: vec![media, paddle],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub launch_at_startup: bool,
    pub auto_check_updates: bool,
    pub ui_language: UiLanguage,
    pub theme: ThemeConfig,
    pub keybindings: KeybindingsConfig,
    pub clipboard_watch: ClipboardWatchConfig,
    pub auto_copy_ocr_text: bool,
    #[serde(default = "default_true")]
    pub merge_ocr_paragraphs: bool,
    pub screenshot_mode: ScreenshotTranslateMode,
    pub ocr: OcrSettings,
    pub model_profiles: Vec<ModelProfile>,
    pub agent_profiles: Vec<AgentProfile>,
    pub default_agent_profile_id: Option<String>,
    pub target_lang: String,
}

fn default_true() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            launch_at_startup: false,
            auto_check_updates: true,
            ui_language: UiLanguage::System,
            theme: ThemeConfig::default(),
            keybindings: KeybindingsConfig::default(),
            clipboard_watch: ClipboardWatchConfig::default(),
            auto_copy_ocr_text: true,
            merge_ocr_paragraphs: true,
            screenshot_mode: ScreenshotTranslateMode::TextExtract,
            ocr: OcrSettings::default(),
            model_profiles: Vec::new(),
            agent_profiles: Vec::new(),
            default_agent_profile_id: None,
            target_lang: "zh-CN".into(),
        }
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("无法确定用户配置目录")]
    MissingConfigDirectory,
    #[error("配置路径缺少文件名 {0}")]
    InvalidPath(PathBuf),
    #[error("无法读写配置文件 {0}")]
    Io(#[from] std::io::Error),
    #[error("配置文件 JSON 错误 {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Hotkey(#[from] HotkeyError),
    #[error("配置项 {0} 含有明文凭据，请用 secret_ref 引用密钥")]
    InlineCredential(String),
}

impl AppConfig {
    /// Windows 使用 %APPDATA%\FoxGloss\config.json。
    pub fn config_path() -> Result<PathBuf, ConfigError> {
        #[cfg(windows)]
        let dir = env::var_os("APPDATA").map(PathBuf::from);
        #[cfg(not(windows))]
        let dir = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| env::home_dir().map(|home| home.join(".config")));

        let dir = dir
            .filter(|p| p.is_absolute())
            .ok_or(ConfigError::MissingConfigDirectory)?;
        Ok(dir.join("FoxGloss").join("config.json"))
    }

    /// 文件不存在时返回 I/O 错误。首次启动可用 AppConfig::default() 创建配置。
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let config: Self = serde_json::from_slice(&fs::read(path)?)?;
        config.validate()?;
        Ok(config)
    }

    /// 在目标目录同步写完临时文件，再原子替换原文件。
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        self.validate()?;
        let path = path.as_ref();
        let parent = path
            .parent()
            .ok_or_else(|| ConfigError::InvalidPath(path.to_owned()))?;
        fs::create_dir_all(parent)?;
        let mut temp = NamedTempFile::new_in(parent)?;
        temp.write_all(&serde_json::to_vec_pretty(self)?)?;
        temp.as_file().sync_all()?;
        temp.persist(path).map_err(|e| e.error)?;
        Ok(())
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        self.keybindings.check_conflicts()?;
        credentials::validate(self)
    }
}
