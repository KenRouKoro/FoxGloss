use super::*;

#[derive(Default)]
pub struct UnsupportedPlatformBackend;

impl CaptureBackend for UnsupportedPlatformBackend {
    fn monitors(&self) -> Result<Vec<MonitorInfo>, CaptureError> {
        Err(CaptureError::UnsupportedPlatform)
    }

    fn capture(&self, _: CaptureTarget) -> Result<CaptureRegion, CaptureError> {
        Err(CaptureError::UnsupportedPlatform)
    }

    fn cursor_position(&self) -> Result<(i32, i32), CaptureError> {
        Err(CaptureError::UnsupportedPlatform)
    }

    fn foreground_window(&self) -> Result<Option<ForegroundWindow>, CaptureError> {
        Err(CaptureError::UnsupportedPlatform)
    }
}

impl SelectionBackend for UnsupportedPlatformBackend {
    fn selection(&self) -> Result<SelectionOutcome, CaptureError> {
        Err(CaptureError::UnsupportedPlatform)
    }
}

impl ClipboardWatcher for UnsupportedPlatformBackend {
    fn configure_clipboard(&self, _: ClipboardWatchConfig) -> Result<(), CaptureError> {
        Err(CaptureError::UnsupportedPlatform)
    }

    fn poll_clipboard(&self) -> Result<Option<ClipboardEvent>, CaptureError> {
        Err(CaptureError::UnsupportedPlatform)
    }

    fn write_clipboard_text(&self, _: &str) -> Result<(), CaptureError> {
        Err(CaptureError::UnsupportedPlatform)
    }
}

impl HotkeyBackend for UnsupportedPlatformBackend {
    fn update_hotkeys(&mut self, _: &KeybindingsConfig) -> Result<(), Vec<CaptureError>> {
        Err(vec![CaptureError::UnsupportedPlatform])
    }

    fn hotkey_events(&self) -> Result<&Receiver<ActionId>, CaptureError> {
        Err(CaptureError::UnsupportedPlatform)
    }
}

#[cfg(test)]
#[test]
fn unsupported_operations_report_the_platform() {
    let mut backend = UnsupportedPlatformBackend;
    assert!(matches!(
        backend.monitors(),
        Err(CaptureError::UnsupportedPlatform)
    ));
    assert!(matches!(
        backend.capture(CaptureTarget::VirtualDesktop),
        Err(CaptureError::UnsupportedPlatform)
    ));
    assert!(matches!(
        backend.cursor_position(),
        Err(CaptureError::UnsupportedPlatform)
    ));
    assert!(matches!(
        backend.foreground_window(),
        Err(CaptureError::UnsupportedPlatform)
    ));
    assert!(matches!(
        backend.selection(),
        Err(CaptureError::UnsupportedPlatform)
    ));
    assert!(matches!(
        backend.configure_clipboard(ClipboardWatchConfig::default()),
        Err(CaptureError::UnsupportedPlatform)
    ));
    assert!(matches!(
        backend.poll_clipboard(),
        Err(CaptureError::UnsupportedPlatform)
    ));
    assert!(matches!(
        backend.write_clipboard_text("test"),
        Err(CaptureError::UnsupportedPlatform)
    ));
    assert!(matches!(
        backend.hotkey_events(),
        Err(CaptureError::UnsupportedPlatform)
    ));
    assert!(matches!(
        backend
            .update_hotkeys(&KeybindingsConfig::default())
            .unwrap_err()
            .as_slice(),
        [CaptureError::UnsupportedPlatform]
    ));
}
