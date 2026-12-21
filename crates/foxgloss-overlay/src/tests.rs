use super::*;
use foxgloss_core::ocr::{OcrBlock, OcrLine};

fn capture() -> CaptureRegion {
    CaptureRegion {
        image_rgba: vec![128; 40 * 30 * 4],
        width: 40,
        height: 30,
        screen_origin_px: (-1200, 80),
        scale_factor: 1.5,
    }
}

fn bbox() -> BoundingBox {
    BoundingBox {
        x: 1.0,
        y: 3.0,
        width: 18.5,
        height: 10.0,
        quad: Some([(1.0, 4.0), (19.0, 3.0), (19.5, 11.0), (1.5, 13.0)]),
    }
}

fn line(id: u32) -> OcrLine {
    OcrLine {
        id,
        text: format!("line {id}"),
        confidence: Some(0.8),
        bbox: Some(bbox()),
        detected_lang: None,
    }
}

fn block(block_id: u32, reading_order: u32, line_ids: Vec<u32>) -> OcrBlock {
    OcrBlock {
        block_id,
        reading_order,
        text: format!("block {block_id}"),
        line_ids,
        bbox: Some(bbox()),
    }
}

fn document(lines: Vec<OcrLine>, blocks: Vec<OcrBlock>) -> OcrDocument {
    OcrDocument {
        provider_id: "test".into(),
        full_text: "edited text".into(),
        lines,
        blocks,
        elapsed_ms: 20,
    }
}

#[test]
fn placed_blocks_follow_reading_order_and_replace_their_lines_once() {
    let doc = document(
        vec![line(1), line(2), line(3)],
        vec![block(1, 2, vec![1, 2]), block(3, 1, vec![3])],
    );
    let translations = BTreeMap::from([
        ("block:1".into(), "后".into()),
        ("block:3".into(), "先".into()),
        ("line:1".into(), "已覆盖".into()),
        ("line:3".into(), "已覆盖".into()),
    ]);
    let plan = build_render_plan(capture(), &doc, &translations);
    assert_eq!(plan.base_capture, capture());
    assert_eq!(
        plan.entries,
        [
            OverlayTextEntry {
                item_id: "block:3".into(),
                bbox: bbox(),
                source_text: "block 3".into(),
                translated_text: "先".into()
            },
            OverlayTextEntry {
                item_id: "block:1".into(),
                bbox: bbox(),
                source_text: "block 1".into(),
                translated_text: "后".into()
            },
        ]
    );
}

#[test]
fn missing_block_coordinates_or_translation_leave_lines_available() {
    let mut no_coords = block(1, 1, vec![1]);
    no_coords.bbox = None;
    let doc = document(
        vec![line(2), line(1)],
        vec![no_coords, block(2, 2, vec![2])],
    );
    let translations = BTreeMap::from([
        ("block:1".into(), "无坐标".into()),
        ("line:1".into(), "甲".into()),
        ("line:2".into(), "乙".into()),
    ]);
    let plan = build_render_plan(capture(), &doc, &translations);
    assert_eq!(plan.entries.len(), 2);
    assert_eq!(plan.entries[0].item_id, "line:2");
    assert_eq!(plan.entries[0].translated_text, "乙");
    assert_eq!(plan.entries[1].source_text, "line 1");
    assert_eq!(plan.entries[1].translated_text, "甲");
    assert_eq!(plan.entries[1].bbox, bbox());
}

#[test]
fn independent_line_and_block_with_the_same_number_are_distinct() {
    let doc = document(vec![line(4)], vec![block(4, 1, vec![])]);
    let translations = BTreeMap::from([
        (doc.lines[0].item_id(), "行".into()),
        (doc.blocks[0].item_id(), "块".into()),
    ]);
    let plan = build_render_plan(capture(), &doc, &translations);
    assert_eq!(plan.entries.len(), 2);
    assert_eq!(plan.entries[0].translated_text, "块");
    assert_eq!(plan.entries[1].translated_text, "行");
}

#[test]
fn line_only_document_omits_untranslated_unpositioned_and_unknown_items() {
    let mut unpositioned = line(2);
    unpositioned.bbox = None;
    let doc = document(vec![line(1), unpositioned, line(3)], vec![]);
    let translations = BTreeMap::from([
        ("line:1".into(), "有效".into()),
        ("line:2".into(), "无坐标".into()),
        ("line:4".into(), "未知行".into()),
    ]);
    let plan = build_render_plan(capture(), &doc, &translations);
    assert_eq!(plan.entries.len(), 1);
    assert_eq!(plan.entries[0].item_id, "line:1");
    assert_eq!(plan.entries[0].translated_text, "有效");
}

#[test]
fn placeholder_always_reports_not_implemented() {
    let renderer: &dyn OverlayRenderer = &PlaceholderOverlayRenderer;
    assert!(!renderer.is_implemented());
    let doc = document(vec![line(3)], vec![]);
    let empty = build_render_plan(capture(), &doc, &BTreeMap::new());
    assert!(empty.entries.is_empty());
    let filled = build_render_plan(
        capture(),
        &doc,
        &BTreeMap::from([("line:3".into(), "译文".into())]),
    );
    for plan in [empty, filled] {
        assert_eq!(renderer.render(&plan), Err(OverlayError::NotImplementedYet));
    }
}
