use foxgloss_core::geometry::CaptureRegion;
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, GetLastError, LPARAM, POINT, RECT, SetLastError, TRUE},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO},
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
                SetThreadDpiAwarenessContext,
            },
            WindowsAndMessaging::{
                GetCursorPos, GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW,
                GetWindowThreadProcessId, MONITORINFOF_PRIMARY,
            },
        },
    },
    core::{BOOL, Error},
};

use super::WindowsBackend;
use crate::{
    CaptureBackend, CaptureError, CaptureTarget, ForegroundWindow, MonitorInfo, PixelRect,
    geometry::capture_desktop,
};

fn desktop_error(error: Error) -> CaptureError {
    CaptureError::Desktop(error.to_string())
}

// 仅切换当前线程，避免改变宿主窗口的 DPI 模式。
fn physical_pixels<T>(read: impl FnOnce() -> Result<T, CaptureError>) -> Result<T, CaptureError> {
    let previous = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE) };
    if previous.0.is_null() {
        return Err(desktop_error(Error::from_thread()));
    }
    let result = read();
    if unsafe { SetThreadDpiAwarenessContext(previous) }
        .0
        .is_null()
    {
        return Err(desktop_error(Error::from_thread()));
    }
    result
}

unsafe extern "system" fn collect_monitor(
    handle: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // EnumDisplayMonitors 在调用线程上同步遍历，data 借用当前的 handles。
    unsafe { (&mut *(data.0 as *mut Vec<HMONITOR>)).push(handle) };
    TRUE
}

fn pixel_rect(r: RECT) -> PixelRect {
    PixelRect::new(
        r.left,
        r.top,
        r.right.abs_diff(r.left),
        r.bottom.abs_diff(r.top),
    )
}

fn enumerate() -> Result<Vec<MonitorInfo>, CaptureError> {
    let mut handles = Vec::<HMONITOR>::new();
    unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM(&raw mut handles as isize),
        )
        .ok()
        .map_err(desktop_error)?;
    }
    if handles.is_empty() {
        return Err(CaptureError::NoMonitors);
    }
    handles
        .into_iter()
        .map(|handle| {
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let (mut dpi_x, mut dpi_y) = (0, 0);
            unsafe {
                GetMonitorInfoW(handle, &mut info)
                    .ok()
                    .map_err(desktop_error)?;
                GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)
                    .map_err(desktop_error)?;
            }
            Ok(MonitorInfo {
                id: handle.0 as u32,
                bounds: pixel_rect(info.rcMonitor),
                work_area: pixel_rect(info.rcWork),
                scale_factor: dpi_x as f32 / 96.0,
                is_primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
            })
        })
        .collect()
}

fn cursor() -> Result<(i32, i32), CaptureError> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.map_err(desktop_error)?;
    Ok((point.x, point.y))
}

fn pixels(monitor: &MonitorInfo) -> Result<Vec<u8>, CaptureError> {
    let rect = monitor.bounds;
    let failed = |e: xcap::XCapError| CaptureError::CaptureFailed(e.to_string());
    let screen = xcap::Monitor::from_point(rect.x, rect.y).map_err(failed)?;
    if screen.id().map_err(failed)? != monitor.id {
        return Err(CaptureError::MonitorNotFound(monitor.id));
    }
    let image = screen.capture_image().map_err(failed)?;
    if image.dimensions() != (rect.width, rect.height) {
        return Err(CaptureError::CaptureFailed(format!(
            "显示器 {} 的分辨率已改变",
            monitor.id
        )));
    }
    Ok(image.into_raw())
}

impl CaptureBackend for WindowsBackend {
    fn monitors(&self) -> Result<Vec<MonitorInfo>, CaptureError> {
        physical_pixels(enumerate)
    }

    fn capture(&self, target: CaptureTarget) -> Result<CaptureRegion, CaptureError> {
        physical_pixels(|| {
            let screens = enumerate()?;
            let screen = match target {
                CaptureTarget::VirtualDesktop => return capture_desktop(&screens, pixels),
                CaptureTarget::Monitor(id) => screens
                    .iter()
                    .find(|m| m.id == id)
                    .ok_or(CaptureError::MonitorNotFound(id))?,
                CaptureTarget::CursorMonitor => {
                    let point = cursor()?;
                    screens
                        .iter()
                        .find(|m| m.bounds.contains(point))
                        .ok_or(CaptureError::NoMonitors)?
                }
            };
            Ok(CaptureRegion {
                image_rgba: pixels(screen)?,
                width: screen.bounds.width,
                height: screen.bounds.height,
                screen_origin_px: (screen.bounds.x, screen.bounds.y),
                scale_factor: screen.scale_factor,
            })
        })
    }

    fn cursor_position(&self) -> Result<(i32, i32), CaptureError> {
        physical_pixels(cursor)
    }

    fn foreground_window(&self) -> Result<Option<ForegroundWindow>, CaptureError> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_invalid() {
                return Ok(None);
            }
            let mut process_id = 0;
            if GetWindowThreadProcessId(hwnd, Some(&mut process_id)) == 0 {
                return Err(desktop_error(Error::from_thread()));
            }
            SetLastError(ERROR_SUCCESS);
            let len = GetWindowTextLengthW(hwnd);
            if len == 0 && GetLastError() != ERROR_SUCCESS {
                return Err(desktop_error(Error::from_thread()));
            }
            let mut title = vec![0; len as usize + 1];
            SetLastError(ERROR_SUCCESS);
            let count = GetWindowTextW(hwnd, &mut title);
            if count == 0 && GetLastError() != ERROR_SUCCESS {
                return Err(desktop_error(Error::from_thread()));
            }
            Ok(Some(ForegroundWindow {
                handle: hwnd.0 as usize,
                process_id,
                title: String::from_utf16_lossy(&title[..count as usize]),
            }))
        }
    }
}
