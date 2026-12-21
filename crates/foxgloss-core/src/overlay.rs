use serde::{Deserialize, Serialize};

use crate::geometry::{BoundingBox, CaptureRegion};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotTranslateMode {
    #[default]
    TextExtract,
    ImageOverlay,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayTextEntry {
    pub item_id: String,
    pub bbox: BoundingBox,
    pub source_text: String,
    pub translated_text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayRenderPlan {
    pub base_capture: CaptureRegion,
    pub entries: Vec<OverlayTextEntry>,
}
