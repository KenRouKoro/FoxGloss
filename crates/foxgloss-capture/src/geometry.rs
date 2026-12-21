use foxgloss_core::geometry::CaptureRegion;

use crate::CaptureError;

/// 虚拟桌面物理坐标。右边和下边不属于矩形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn right(self) -> i64 {
        self.x as i64 + self.width as i64
    }

    fn bottom(self) -> i64 {
        self.y as i64 + self.height as i64
    }

    pub fn contains(self, (x, y): (i32, i32)) -> bool {
        self.x <= x && (x as i64) < self.right() && self.y <= y && (y as i64) < self.bottom()
    }

    fn overlap(self, other: Self) -> u64 {
        let w = self.right().min(other.right()) - self.x.max(other.x) as i64;
        let h = self.bottom().min(other.bottom()) - self.y.max(other.y) as i64;
        w.max(0) as u64 * h.max(0) as u64
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorInfo {
    pub id: u32,
    pub bounds: PixelRect,
    pub work_area: PixelRect,
    pub scale_factor: f32,
    pub is_primary: bool,
}

fn rgba_len(width: u32, height: u32) -> Result<usize, CaptureError> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| CaptureError::CaptureFailed("图像尺寸过大".into()))
}

/// 按桌面物理坐标裁剪冻结的截图。跨屏选区使用覆盖面积最大的屏幕，面积相同时优先主屏。
pub fn crop_region(
    image: &CaptureRegion,
    rect: PixelRect,
    monitors: &[MonitorInfo],
) -> Result<CaptureRegion, CaptureError> {
    let (x, y) = image.screen_origin_px;
    let bounds = PixelRect::new(x, y, image.width, image.height);
    if rect.width == 0
        || rect.height == 0
        || bounds.overlap(rect) != u64::from(rect.width) * u64::from(rect.height)
    {
        return Err(CaptureError::CropOutOfBounds(rect));
    }
    if image.image_rgba.len() != rgba_len(image.width, image.height)? {
        return Err(CaptureError::CaptureFailed(
            "RGBA 长度与截图尺寸不符".into(),
        ));
    }
    let (area, monitor) = monitors
        .iter()
        .map(|m| (rect.overlap(m.bounds), m))
        .max_by_key(|(area, m)| (*area, m.is_primary))
        .ok_or(CaptureError::NoMonitors)?;
    if area == 0 {
        return Err(CaptureError::CropOutOfBounds(rect));
    }
    let stride = image.width as usize * 4;
    let row_len = rect.width as usize * 4;
    let offset = rect.y.abs_diff(y) as usize * stride + rect.x.abs_diff(x) as usize * 4;
    let mut image_rgba = Vec::with_capacity(row_len * rect.height as usize);
    for row in 0..rect.height as usize {
        let start = offset + row * stride;
        image_rgba.extend_from_slice(&image.image_rgba[start..start + row_len]);
    }
    Ok(CaptureRegion {
        image_rgba,
        width: rect.width,
        height: rect.height,
        screen_origin_px: (rect.x, rect.y),
        scale_factor: monitor.scale_factor,
    })
}

/// 将浮窗移入工作区，浮窗尺寸大于工作区时缩小该方向的尺寸。
pub fn clamp_popup_to_work_area(popup: PixelRect, work: PixelRect) -> PixelRect {
    let width = popup.width.min(work.width);
    let height = popup.height.min(work.height);
    PixelRect::new(
        (popup.x as i64).clamp(work.x as i64, work.right() - width as i64) as i32,
        (popup.y as i64).clamp(work.y as i64, work.bottom() - height as i64) as i32,
        width,
        height,
    )
}

/// 以光标右下方为快译浮窗的左上角，偏移和尺寸均为物理像素。
pub fn popup_near_cursor(
    cursor: (i32, i32),
    size: (u32, u32),
    offset: (u32, u32),
    work: PixelRect,
) -> PixelRect {
    let x = cursor.0.saturating_add_unsigned(offset.0);
    let y = cursor.1.saturating_add_unsigned(offset.1);
    clamp_popup_to_work_area(PixelRect::new(x, y, size.0, size.1), work)
}

/// 依次尝试右、下、左、上。四侧都放不下时，贴在剩余空间最多的一侧并居中。
pub fn anchor_popup_near_rect(
    rect: PixelRect,
    size: (u32, u32),
    gap: u32,
    work: PixelRect,
) -> PixelRect {
    let w = size.0.min(work.width) as i64;
    let h = size.1.min(work.height) as i64;
    let g = gap as i64;
    let x = rect.x as i64 + (rect.width as i64 - w) / 2;
    let y = rect.y as i64 + (rect.height as i64 - h) / 2;
    let right = rect.right() + g;
    let below = rect.bottom() + g;
    let left = rect.x as i64 - g - w;
    let above = rect.y as i64 - g - h;
    let candidates = [
        (work.right() - right - w, right, y),
        (work.bottom() - below - h, x, below),
        (left - work.x as i64, left, y),
        (above - work.y as i64, x, above),
    ];
    let mut best = candidates[0];
    for candidate in candidates {
        if candidate.0 > best.0 {
            best = candidate;
        }
        if best.0 >= 0 {
            break;
        }
    }
    let (_, x, y) = best;
    clamp_popup_to_work_area(PixelRect::new(x as i32, y as i32, w as u32, h as u32), work)
}

#[cfg(any(windows, test))]
pub(crate) fn capture_desktop(
    monitors: &[MonitorInfo],
    mut capture: impl FnMut(&MonitorInfo) -> Result<Vec<u8>, CaptureError>,
) -> Result<CaptureRegion, CaptureError> {
    let primary = monitors
        .iter()
        .find(|m| m.is_primary)
        .ok_or(CaptureError::NoMonitors)?;
    let mut x = primary.bounds.x;
    let mut y = primary.bounds.y;
    let mut right = primary.bounds.right();
    let mut bottom = primary.bounds.bottom();
    for m in monitors {
        x = x.min(m.bounds.x);
        y = y.min(m.bounds.y);
        right = right.max(m.bounds.right());
        bottom = bottom.max(m.bounds.bottom());
    }
    let width = (right - x as i64) as u32;
    let height = (bottom - y as i64) as u32;
    let mut image_rgba = vec![0; rgba_len(width, height)?];
    for m in monitors {
        let pixels = capture(m)?;
        let rect = m.bounds;
        let dx = rect.x.abs_diff(x) as usize;
        let dy = rect.y.abs_diff(y) as usize;
        for (row, data) in pixels.chunks_exact(rect.width as usize * 4).enumerate() {
            let start = ((dy + row) * width as usize + dx) * 4;
            image_rgba[start..start + data.len()].copy_from_slice(data);
        }
    }
    Ok(CaptureRegion {
        image_rgba,
        width,
        height,
        screen_origin_px: (x, y),
        scale_factor: primary.scale_factor,
    })
}
