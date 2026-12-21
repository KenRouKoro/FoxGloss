use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    QuickTranslate,
    ScreenshotSelector,
    ScreenshotTranslate,
    ScreenshotOverlayPlaceholder,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowBehaviorPolicy {
    pub allow_maximize: bool,
    pub auto_close_on_blur: bool,
    pub blur_grace_ms: u64,
    pub supports_pin: bool,
}

impl WindowKind {
    pub const fn policy(self) -> WindowBehaviorPolicy {
        WindowBehaviorPolicy {
            allow_maximize: false,
            auto_close_on_blur: !matches!(self, Self::Settings),
            blur_grace_ms: 150,
            supports_pin: matches!(self, Self::QuickTranslate | Self::ScreenshotTranslate),
        }
    }
}
