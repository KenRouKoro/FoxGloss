use crate::{CaptureBackend, CaptureError, CaptureTarget, ClipboardWatcher, WindowsBackend};
use foxgloss_core::config::ClipboardWatchConfig;

#[test]
fn enables_and_disables_clipboard_watching_without_reading_text() {
    let backend = WindowsBackend::default();
    backend
        .configure_clipboard(ClipboardWatchConfig {
            enabled: true,
            ..Default::default()
        })
        .unwrap();
    backend
        .configure_clipboard(ClipboardWatchConfig::default())
        .unwrap();
    assert_eq!(backend.poll_clipboard().unwrap(), None);
}

#[test]
fn enumerates_physical_monitors_cursor_and_foreground_window() {
    let backend = WindowsBackend::default();
    let monitors = backend.monitors().unwrap();
    assert_eq!(monitors.iter().filter(|m| m.is_primary).count(), 1);
    for m in &monitors {
        assert!(m.scale_factor > 0.0);
        assert!(m.bounds.width > 0 && m.bounds.height > 0);
        assert!(m.bounds.contains((m.work_area.x, m.work_area.y)));
        assert!(m.work_area.width <= m.bounds.width && m.work_area.height <= m.bounds.height);
    }
    let point = backend.cursor_position().unwrap();
    assert!(monitors.iter().any(|m| m.bounds.contains(point)));
    if let Some(window) = backend.foreground_window().unwrap() {
        assert_ne!(window.handle, 0);
        assert_ne!(window.process_id, 0);
    }
    assert!(matches!(
        backend.capture(CaptureTarget::Monitor(0)),
        Err(CaptureError::MonitorNotFound(0))
    ));
    assert_eq!(backend.poll_clipboard().unwrap(), None);
}

#[test]
fn real_capture_matches_monitor_and_desktop_dimensions() {
    let backend = WindowsBackend::default();
    let monitors = backend.monitors().unwrap();
    for m in &monitors {
        let image = backend.capture(CaptureTarget::Monitor(m.id)).unwrap();
        assert_eq!(image.screen_origin_px, (m.bounds.x, m.bounds.y));
        assert_eq!(image.scale_factor, m.scale_factor);
        assert_eq!(
            (image.width, image.height),
            (m.bounds.width, m.bounds.height)
        );
        assert_eq!(
            image.image_rgba.len(),
            image.width as usize * image.height as usize * 4
        );
    }
    let virtual_screen = backend.capture(CaptureTarget::VirtualDesktop).unwrap();
    assert_eq!(
        virtual_screen.screen_origin_px,
        (
            monitors.iter().map(|m| m.bounds.x).min().unwrap(),
            monitors.iter().map(|m| m.bounds.y).min().unwrap()
        )
    );
    let screen = backend.capture(CaptureTarget::CursorMonitor).unwrap();
    assert!(
        monitors
            .iter()
            .any(|m| (m.bounds.x, m.bounds.y) == screen.screen_origin_px)
    );
}
