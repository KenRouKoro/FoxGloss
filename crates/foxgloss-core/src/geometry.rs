use serde::{Deserialize, Serialize};

/// 以截图左上角为原点，单位为物理像素。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoundingBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// 倾斜文字的四个顶点。
    pub quad: Option<[(f32, f32); 4]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureRegion {
    pub image_rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// 截图左上角在虚拟桌面上的物理像素坐标。
    pub screen_origin_px: (i32, i32),
    pub scale_factor: f32,
}
