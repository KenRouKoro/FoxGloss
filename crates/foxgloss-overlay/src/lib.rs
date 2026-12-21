use std::collections::{BTreeMap, HashSet};

use foxgloss_core::{
    geometry::{BoundingBox, CaptureRegion},
    ocr::OcrDocument,
    overlay::{OverlayRenderPlan, OverlayTextEntry},
};
use thiserror::Error;

#[cfg(test)]
mod tests;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum OverlayError {
    #[error("原图覆写尚未实现")]
    NotImplementedYet,
}

pub trait OverlayRenderer: Send + Sync {
    fn is_implemented(&self) -> bool;
    fn render(&self, plan: &OverlayRenderPlan) -> Result<Vec<u8>, OverlayError>;
}

pub struct PlaceholderOverlayRenderer;

impl OverlayRenderer for PlaceholderOverlayRenderer {
    fn is_implemented(&self) -> bool {
        false
    }

    fn render(&self, _plan: &OverlayRenderPlan) -> Result<Vec<u8>, OverlayError> {
        Err(OverlayError::NotImplementedYet)
    }
}

/// 译文以 OcrBlock::item_id 或 OcrLine::item_id 为键。
/// 先按阅读顺序放置有坐标和译文的块，再按文档顺序补入未覆盖的行。
pub fn build_render_plan(
    base_capture: CaptureRegion,
    doc: &OcrDocument,
    translations: &BTreeMap<String, String>,
) -> OverlayRenderPlan {
    let entry = |item_id: String, bbox: Option<BoundingBox>, source: &str| {
        Some(OverlayTextEntry {
            bbox: bbox?,
            translated_text: translations.get(&item_id)?.clone(),
            item_id,
            source_text: source.to_owned(),
        })
    };
    let mut blocks: Vec<_> = doc.blocks.iter().collect();
    blocks.sort_by_key(|block| block.reading_order);
    let mut entries = Vec::new();
    let mut covered = HashSet::new();
    for block in blocks {
        if let Some(text) = entry(block.item_id(), block.bbox, &block.text) {
            entries.push(text);
            covered.extend(block.line_ids.iter().copied());
        }
    }
    entries.extend(
        doc.lines
            .iter()
            .filter(|line| !covered.contains(&line.id))
            .filter_map(|line| entry(line.item_id(), line.bbox, &line.text)),
    );
    OverlayRenderPlan {
        base_capture,
        entries,
    }
}
