use std::{
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::{
            Accessibility::{
                CUIAutomation, IUIAutomation, IUIAutomationTextPattern, UIA_TextPatternId,
            },
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
                KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_C, VK_CONTROL,
                VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT,
                VK_SHIFT,
            },
        },
    },
    core::Error,
};

use super::WindowsBackend;
use crate::{CaptureError, SelectionBackend, SelectionOutcome, SelectionSource};

fn focused_selection() -> windows::core::Result<String> {
    unsafe {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let focused = automation.GetFocusedElement()?;
        let pattern: IUIAutomationTextPattern = focused.GetCurrentPatternAs(UIA_TextPatternId)?;
        let ranges = pattern.GetSelection()?;
        let mut selections = Vec::new();
        for index in 0..ranges.Length()? {
            let text = ranges.GetElement(index)?.GetText(-1)?.to_string();
            if !text.trim().is_empty() {
                selections.push(text);
            }
        }
        Ok(selections.join("\n"))
    }
}

fn automation_text() -> windows::core::Result<String> {
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_MULTITHREADED);
        if initialized == RPC_E_CHANGED_MODE {
            // 宿主已将当前线程初始化为 STA。
            return focused_selection();
        }
        initialized.ok()?;
        let result = focused_selection();
        CoUninitialize();
        result
    }
}

fn key(vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> Result<(), CaptureError> {
    let count = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) } as usize;
    if count != inputs.len() {
        return Err(CaptureError::Input(format!(
            "已发送 {count}/{} 个按键事件，{}",
            inputs.len(),
            Error::from_thread()
        )));
    }
    Ok(())
}

fn pressed(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
}

fn modifier_releases(is_down: impl Fn(VIRTUAL_KEY) -> bool) -> Vec<INPUT> {
    [
        VK_LMENU,
        VK_RMENU,
        VK_LSHIFT,
        VK_RSHIFT,
        VK_LCONTROL,
        VK_RCONTROL,
    ]
    .into_iter()
    .filter(|&vk| is_down(vk))
    .map(|vk| {
        let flags = if matches!(vk, VK_RMENU | VK_RCONTROL) {
            KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY
        } else {
            KEYEVENTF_KEYUP
        };
        key(vk, flags)
    })
    .collect()
}

fn wait_for_modifiers() -> Result<(), CaptureError> {
    let deadline = Instant::now() + Duration::from_millis(180);
    while [VK_MENU, VK_SHIFT, VK_CONTROL].into_iter().any(pressed) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            let releases = modifier_releases(pressed);
            if !releases.is_empty() {
                send(&releases)?;
            }
            break;
        }
        thread::sleep(remaining.min(Duration::from_millis(5)));
    }
    Ok(())
}

fn copy_keys() -> [INPUT; 4] {
    [
        key(VK_CONTROL, KEYBD_EVENT_FLAGS(0)),
        key(VK_C, KEYBD_EVENT_FLAGS(0)),
        key(VK_C, KEYEVENTF_KEYUP),
        key(VK_CONTROL, KEYEVENTF_KEYUP),
    ]
}

fn select(
    automation: windows::core::Result<String>,
    copy: impl FnOnce() -> Result<SelectionOutcome, CaptureError>,
) -> Result<SelectionOutcome, CaptureError> {
    match automation {
        Ok(text) if !text.is_empty() => Ok(SelectionOutcome::Selected {
            text,
            source: SelectionSource::UiAutomation,
        }),
        Ok(_) | Err(_) => copy(),
    }
}

impl SelectionBackend for WindowsBackend {
    fn selection(&self) -> Result<SelectionOutcome, CaptureError> {
        select(automation_text(), || {
            wait_for_modifiers()?;
            self.copy_selection(|| send(&copy_keys()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automation_selection_skips_copy_and_empty_or_unavailable_uses_it() {
        let selected = select(Ok("选区".into()), || panic!("不应访问剪贴板")).unwrap();
        assert_eq!(
            selected,
            SelectionOutcome::Selected {
                text: "选区".into(),
                source: SelectionSource::UiAutomation
            }
        );
        for result in [Ok(String::new()), Err(Error::empty())] {
            let empty = SelectionOutcome::Empty {
                clipboard_preview: Some("原文".into()),
            };
            assert_eq!(select(result, || Ok(empty.clone())).unwrap(), empty);
        }
    }

    #[test]
    fn plans_only_held_modifier_releases_and_balanced_copy_keys() {
        let releases = modifier_releases(|vk| matches!(vk, VK_RMENU | VK_LSHIFT | VK_LCONTROL));
        assert_eq!(releases.len(), 3);
        for (input, vk) in releases.iter().zip([VK_RMENU, VK_LSHIFT, VK_LCONTROL]) {
            let event = unsafe { input.Anonymous.ki };
            assert_eq!(event.wVk, vk);
            assert!(event.dwFlags.contains(KEYEVENTF_KEYUP));
            assert_eq!(
                event.dwFlags.contains(KEYEVENTF_EXTENDEDKEY),
                vk == VK_RMENU
            );
        }
        let events = copy_keys().map(|input| {
            let event = unsafe { input.Anonymous.ki };
            (event.wVk, event.dwFlags.contains(KEYEVENTF_KEYUP))
        });
        assert_eq!(
            events,
            [
                (VK_CONTROL, false),
                (VK_C, false),
                (VK_C, true),
                (VK_CONTROL, true)
            ]
        );
    }
}
