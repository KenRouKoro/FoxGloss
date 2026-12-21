use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
};

use foxgloss_core::config::{ActionId, KeybindingsConfig};
use windows::{
    Win32::{
        Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, HWND, LPARAM, WPARAM},
        UI::{
            Input::KeyboardAndMouse::{
                HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
            },
            WindowsAndMessaging::{
                DestroyWindow, DispatchMessageW, GetMessageW, MSG, PostMessageW, WM_APP, WM_HOTKEY,
            },
        },
    },
    core::Error,
};

use super::message_window;
use crate::{
    CaptureError, HotkeyBackend,
    hotkey::{Binding, HotkeyRegistry},
};

const UPDATE: u32 = WM_APP;
const STOP: u32 = WM_APP + 1;
type UpdateResult = Result<(), Vec<CaptureError>>;

struct Update {
    config: KeybindingsConfig,
    reply: Sender<UpdateResult>,
}

pub struct WindowsHotkeys {
    window: usize,
    updates: Sender<Update>,
    events: Receiver<ActionId>,
    worker: Option<JoinHandle<UpdateResult>>,
}

fn thread_error(error: impl ToString) -> CaptureError {
    CaptureError::HotkeyThread(error.to_string())
}

impl WindowsHotkeys {
    pub fn new() -> Result<Self, CaptureError> {
        let (updates, requests) = mpsc::channel();
        let (actions, events) = mpsc::channel();
        let (started, ready) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("foxgloss-hotkeys".into())
            .spawn(move || {
                let window = message_window();
                started
                    .send(window.as_ref().map(|w| w.0 as usize).map_err(thread_error))
                    .map_err(|e| vec![thread_error(e)])?;
                let window = window.map_err(|e| vec![thread_error(e)])?;
                let result = run(window, requests, actions);
                unsafe { DestroyWindow(window) }.map_err(|e| vec![thread_error(e)])?;
                result
            })
            .map_err(thread_error)?;
        let window = ready.recv().map_err(thread_error)??;
        Ok(Self {
            window,
            updates,
            events,
            worker: Some(worker),
        })
    }

    fn post(&self, message: u32) -> UpdateResult {
        unsafe { PostMessageW(Some(HWND(self.window as _)), message, WPARAM(0), LPARAM(0)) }
            .map_err(|e| vec![thread_error(e)])
    }

    fn stop(&mut self) -> UpdateResult {
        if let Some(worker) = self.worker.take() {
            if !worker.is_finished() {
                self.post(STOP)?;
            }
            worker
                .join()
                .map_err(|_| vec![thread_error("消息线程异常退出")])??;
        }
        Ok(())
    }

    /// 等待线程注销所有快捷键，返回注销失败的项。
    pub fn shutdown(mut self) -> UpdateResult {
        self.stop()
    }
}

impl Drop for WindowsHotkeys {
    fn drop(&mut self) {
        if let Err(errors) = self.stop() {
            for error in errors {
                eprintln!("{error}");
            }
        }
    }
}

impl HotkeyBackend for WindowsHotkeys {
    fn update_hotkeys(&mut self, config: &KeybindingsConfig) -> UpdateResult {
        let (reply, result) = mpsc::channel();
        self.updates
            .send(Update {
                config: config.clone(),
                reply,
            })
            .map_err(|e| vec![thread_error(e)])?;
        self.post(UPDATE)?;
        result.recv().map_err(|e| vec![thread_error(e)])?
    }

    fn hotkey_events(&self) -> Result<&Receiver<ActionId>, CaptureError> {
        Ok(&self.events)
    }
}

fn run(window: HWND, requests: Receiver<Update>, actions: Sender<ActionId>) -> UpdateResult {
    let mut registry = HotkeyRegistry::default();
    let register = |b: &Binding| {
        let shortcut = b.shortcut;
        let flags = HOT_KEY_MODIFIERS(shortcut.modifiers) | MOD_NOREPEAT;
        unsafe { RegisterHotKey(Some(window), shortcut.id(), flags, shortcut.key) }.map_err(|e| {
            if e.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() {
                CaptureError::HotkeyOccupied {
                    action: b.action,
                    hotkey: b.hotkey.clone(),
                }
            } else {
                CaptureError::HotkeyFailed {
                    action: b.action,
                    hotkey: b.hotkey.clone(),
                    reason: format!("RegisterHotKey {e}"),
                }
            }
        })
    };
    let unregister = |b: &Binding| {
        unsafe { UnregisterHotKey(Some(window), b.shortcut.id()) }.map_err(|e| {
            CaptureError::HotkeyFailed {
                action: b.action,
                hotkey: b.hotkey.clone(),
                reason: format!("UnregisterHotKey {e}"),
            }
        })
    };
    let mut msg = MSG::default();
    loop {
        match unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 {
            -1 => return Err(vec![thread_error(Error::from_thread())]),
            0 => break,
            _ => {}
        }
        match msg.message {
            STOP => break,
            UPDATE => {
                let request = requests.try_recv().map_err(|e| vec![thread_error(e)])?;
                let result = registry.update(&request.config, register, unregister);
                request
                    .reply
                    .send(result)
                    .map_err(|e| vec![thread_error(e)])?;
            }
            WM_HOTKEY => {
                if let Some(action) = registry.action(msg.wParam.0 as i32) {
                    actions.send(action).map_err(|e| vec![thread_error(e)])?;
                }
            }
            _ => unsafe {
                DispatchMessageW(&msg);
            },
        }
    }
    registry.update(
        &KeybindingsConfig {
            bindings: Default::default(),
        },
        register,
        unregister,
    )
}

#[cfg(test)]
#[test]
fn dispatches_window_messages_and_reports_an_occupied_key() {
    use foxgloss_core::config::{ActionId::*, HotkeySpec};
    use std::{collections::BTreeMap, time::Duration};

    let hotkey: HotkeySpec = "Ctrl+Alt+Shift+F24".parse().unwrap();
    let config = |action| KeybindingsConfig {
        bindings: BTreeMap::from([(action, Some(hotkey.clone()))]),
    };
    let mut first = WindowsHotkeys::new().unwrap();
    let mut second = WindowsHotkeys::new().unwrap();
    first.update_hotkeys(&config(OpenSettings)).unwrap();
    let errors = second
        .update_hotkeys(&config(QuickInputTranslate))
        .unwrap_err();
    assert!(
        matches!(errors.as_slice(), [CaptureError::HotkeyOccupied {
        action: QuickInputTranslate, hotkey: spec
    }] if spec == &hotkey),
        "{errors:?}"
    );
    for action in [OpenSettings, ToggleClipboardWatch] {
        first.update_hotkeys(&config(action)).unwrap();
        // 只给测试自己的消息窗口投递通知。
        unsafe {
            PostMessageW(
                Some(HWND(first.window as _)),
                WM_HOTKEY,
                WPARAM(0x787),
                LPARAM(0x870007),
            )
        }
        .unwrap();
        assert_eq!(
            first
                .hotkey_events()
                .unwrap()
                .recv_timeout(Duration::from_secs(2))
                .unwrap(),
            action
        );
    }
    first.shutdown().unwrap();
    second.update_hotkeys(&config(QuickInputTranslate)).unwrap();
    second.shutdown().unwrap();
}
