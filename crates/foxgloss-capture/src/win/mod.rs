mod clipboard;
mod display;
mod hotkeys;
mod selection;

use std::{sync::Mutex, time::Instant};

use windows::{
    Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE},
    },
    core::w,
};

use crate::DoubleCopyDetector;

pub use hotkeys::WindowsHotkeys;

/// 同一实例用于划词、监听和复制译文。复制取词和轮询共用一把锁，
/// 监听器只会读到还原后的快照或用户后来复制的内容。
pub struct WindowsBackend {
    clipboard: Mutex<DoubleCopyDetector>,
    started: Instant,
}

impl Default for WindowsBackend {
    fn default() -> Self {
        Self {
            clipboard: Mutex::default(),
            started: Instant::now(),
        }
    }
}

fn message_window() -> windows::core::Result<HWND> {
    unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            None,
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    }
}
