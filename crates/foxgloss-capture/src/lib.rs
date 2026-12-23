//! 截屏、划词、剪贴板监听与全局热键。所有桌面坐标均以物理像素表示。

mod clipboard;
mod geometry;
#[cfg(any(windows, test))]
mod hotkey;
#[cfg(test)]
mod tests;
#[cfg(any(not(windows), test))]
mod unsupported;
#[cfg(windows)]
mod win;

use std::sync::mpsc::Receiver;

use foxgloss_core::{
    config::{ActionId, ClipboardWatchConfig, HotkeyError, HotkeySpec, KeybindingsConfig},
    geometry::CaptureRegion,
};
use thiserror::Error;

pub use clipboard::{ClipboardEvent, DoubleCopyDetector};
pub use geometry::{
    MonitorInfo, PixelRect, anchor_popup_near_rect, clamp_popup_to_work_area, crop_region,
    popup_near_cursor,
};
#[cfg(not(windows))]
pub use unsupported::UnsupportedPlatformBackend;
#[cfg(windows)]
pub use win::{WindowsBackend, WindowsHotkeys};

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CaptureError {
    #[error("没有可用的显示器")]
    NoMonitors,
    #[error("找不到显示器 {0}")]
    MonitorNotFound(u32),
    #[error("裁剪区域无效或超出截图范围 {0:?}")]
    CropOutOfBounds(PixelRect),
    #[error("截图失败，{0}")]
    CaptureFailed(String),
    #[error("无法查询桌面信息，{0}")]
    Desktop(String),
    #[error("剪贴板操作失败，{0}")]
    Clipboard(String),
    #[error("发送按键失败，{0}")]
    Input(String),
    #[error("{action:?} 的快捷键 {hotkey} 无效，{source}")]
    InvalidHotkey {
        action: ActionId,
        hotkey: HotkeySpec,
        #[source]
        source: HotkeyError,
    },
    #[error("{action:?} 的快捷键 {hotkey} 已被占用")]
    HotkeyOccupied {
        action: ActionId,
        hotkey: HotkeySpec,
    },
    #[error("{action:?} 的快捷键 {hotkey} 操作失败，{reason}")]
    HotkeyFailed {
        action: ActionId,
        hotkey: HotkeySpec,
        reason: String,
    },
    #[error("快捷键消息线程错误，{0}")]
    HotkeyThread(String),
    #[error("当前平台不支持此操作")]
    UnsupportedPlatform,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureTarget {
    CursorMonitor,
    Monitor(u32),
    /// 原点为虚拟桌面的左上角。整图使用主屏缩放比，裁剪时按选区重新计算。
    VirtualDesktop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundWindow {
    pub handle: usize,
    pub process_id: u32,
    pub title: String,
}

pub trait CaptureBackend: Send + Sync {
    fn monitors(&self) -> Result<Vec<MonitorInfo>, CaptureError>;
    fn capture(&self, target: CaptureTarget) -> Result<CaptureRegion, CaptureError>;
    fn cursor_position(&self) -> Result<(i32, i32), CaptureError>;
    fn foreground_window(&self) -> Result<Option<ForegroundWindow>, CaptureError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionSource {
    UiAutomation,
    ClipboardFallback,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionOutcome {
    Selected {
        text: String,
        source: SelectionSource,
    },
    Empty {
        clipboard_preview: Option<String>,
    },
}

pub trait SelectionBackend: Send + Sync {
    /// 在后台线程调用。复制取词时会等待按键释放和剪贴板更新。
    fn selection(&self) -> Result<SelectionOutcome, CaptureError>;
}

pub trait ClipboardWatcher: Send + Sync {
    fn configure_clipboard(&self, config: ClipboardWatchConfig) -> Result<(), CaptureError>;
    /// 由宿主定时调用（建议每 15 ms 一次）。没有新事件时返回 None。
    fn poll_clipboard(&self) -> Result<Option<ClipboardEvent>, CaptureError>;
    /// 复制原文或译文，监听器跳过这次写入。
    fn write_clipboard_text(&self, text: &str) -> Result<(), CaptureError>;
}

pub trait HotkeyBackend: Send {
    /// 首次注册和后续更新均传入完整配置。各项独立生效，返回所有失败项。
    fn update_hotkeys(&mut self, config: &KeybindingsConfig) -> Result<(), Vec<CaptureError>>;
    fn hotkey_events(&self) -> Result<&Receiver<ActionId>, CaptureError>;
}
