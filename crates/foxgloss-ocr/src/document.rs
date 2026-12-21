use std::time::Instant;

use serde_json::Value;

use crate::{BoundingBox, CaptureRegion, OcrBlock, OcrDocument, OcrError, OcrLine};

pub(crate) fn validate_region(region: &CaptureRegion) -> Result<(), OcrError> {
    let pixels = u64::from(region.width) * u64::from(region.height);
    if pixels == 0 || pixels.checked_mul(4) != Some(region.image_rgba.len() as u64) {
        return Err(OcrError::RecognitionFailed(format!(
            "截图尺寸 {}×{} 与 RGBA 数据长度 {} 不符",
            region.width,
            region.height,
            region.image_rgba.len()
        )));
    }
    Ok(())
}

pub fn encode_png(region: &CaptureRegion) -> Result<Vec<u8>, OcrError> {
    validate_region(region)?;
    let failed = |e: png::EncodingError| OcrError::RecognitionFailed(format!("PNG 编码失败，{e}"));
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, region.width, region.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(failed)?;
    writer
        .write_image_data(&region.image_rgba)
        .map_err(failed)?;
    writer.finish().map_err(failed)?;
    Ok(bytes)
}

pub(crate) fn union(a: BoundingBox, b: BoundingBox) -> BoundingBox {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    BoundingBox {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
        quad: None,
    }
}

pub(crate) fn from_quad(points: [(f32, f32); 4]) -> BoundingBox {
    let mut bbox = points
        .map(|(x, y)| BoundingBox {
            x,
            y,
            width: 0.,
            height: 0.,
            quad: None,
        })
        .into_iter()
        .reduce(union)
        .unwrap();
    bbox.quad = Some(points);
    bbox
}

/// 在线接口可返回矩形对象、[x, y, width, height] 或四个顶点。
pub(crate) fn parse_bbox(value: &Value) -> Result<BoundingBox, OcrError> {
    let invalid = || OcrError::InvalidResponse(format!("无效的文字坐标 {value}"));
    let bbox = if value.is_object() {
        serde_json::from_value(value.clone()).map_err(|_| invalid())?
    } else if let Ok([x, y, width, height]) = serde_json::from_value::<[f32; 4]>(value.clone()) {
        BoundingBox {
            x,
            y,
            width,
            height,
            quad: None,
        }
    } else {
        from_quad(serde_json::from_value(value.clone()).map_err(|_| invalid())?)
    };
    if bbox.width <= 0.
        || bbox.height <= 0.
        || !(bbox.x + bbox.width).is_finite()
        || !(bbox.y + bbox.height).is_finite()
    {
        return Err(invalid());
    }
    Ok(bbox)
}

fn same_paragraph(prev: BoundingBox, next: BoundingBox) -> bool {
    let overlap = (prev.x + prev.width).min(next.x + next.width) - prev.x.max(next.x);
    let gap = next.y - prev.y - prev.height;
    overlap >= 0.4 * prev.width.min(next.width)
        && gap >= -0.35 * prev.height
        && gap <= 0.9 * prev.height.max(next.height)
}

/// 沿用源的阅读顺序。按各段末行的横向重叠和行距合并，允许不同列交替出现。
pub fn cluster_lines(lines: &[OcrLine]) -> Vec<OcrBlock> {
    let mut blocks: Vec<(OcrBlock, Option<BoundingBox>)> = Vec::new();
    for line in lines {
        if let Some(bbox) = line.bbox
            && let Some((block, last)) = blocks
                .iter_mut()
                .rev()
                .find(|(_, last)| last.is_some_and(|prev| same_paragraph(prev, bbox)))
        {
            block.text.push('\n');
            block.text.push_str(&line.text);
            block.line_ids.push(line.id);
            block.bbox = block.bbox.map(|b| union(b, bbox));
            *last = Some(bbox);
        } else {
            let order = blocks.len() as u32;
            blocks.push((
                OcrBlock {
                    block_id: order,
                    reading_order: order,
                    text: line.text.clone(),
                    line_ids: vec![line.id],
                    bbox: line.bbox,
                },
                line.bbox,
            ));
        }
    }
    blocks.into_iter().map(|(block, _)| block).collect()
}

pub(crate) fn line(id: usize, text: &str, bbox: Option<BoundingBox>) -> OcrLine {
    OcrLine {
        id: id as u32,
        text: text.into(),
        bbox,
        detected_lang: None,
        confidence: None,
    }
}

pub(crate) fn plain_lines(text: &str) -> Vec<OcrLine> {
    text.lines()
        .enumerate()
        .map(|(i, s)| line(i, s, None))
        .collect()
}

pub(crate) fn document(
    provider: &str,
    mut lines: Vec<OcrLine>,
    include_bboxes: bool,
    start: Instant,
) -> Result<OcrDocument, OcrError> {
    if lines.iter().all(|l| l.text.trim().is_empty()) {
        return Err(OcrError::NoText);
    }
    let full_text = lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let mut blocks = cluster_lines(&lines);
    if !include_bboxes {
        for line in &mut lines {
            line.bbox = None;
        }
        for block in &mut blocks {
            block.bbox = None;
        }
    }
    Ok(OcrDocument {
        provider_id: provider.into(),
        full_text,
        lines,
        blocks,
        elapsed_ms: start.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_preserves_channels_and_alpha() {
        let mut region = CaptureRegion {
            width: 2,
            height: 1,
            image_rgba: vec![200, 111, 0, 13, 0, 23, 220, 255],
            screen_origin_px: (-300, 200),
            scale_factor: 1.75,
        };
        let bytes = encode_png(&region).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut pixels = [0; 8];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!(
            (info.width, info.height, info.color_type),
            (2, 1, png::ColorType::Rgba)
        );
        assert_eq!(pixels.as_slice(), region.image_rgba);
        region.image_rgba.pop();
        assert!(encode_png(&region).is_err());
        region.width = u32::MAX;
        region.height = u32::MAX;
        assert!(encode_png(&region).is_err());
    }

    #[test]
    fn groups_interleaved_columns_and_preserves_original_lines() {
        let rect = |x, y, width, height| BoundingBox {
            x,
            y,
            width,
            height,
            quad: None,
        };
        let tilted = from_quad([(2., 6.), (54., 5.), (54., 14.), (2., 15.)]);
        let rows = [
            line(8, "A", Some(tilted)),
            line(9, "B", Some(rect(200., 5., 20., 10.))),
            line(11, "C", Some(rect(3., 18., 65., 10.))),
            line(12, "D", Some(rect(4., 60., 20., 10.))),
            line(13, "E", None),
        ];
        let blocks = cluster_lines(&rows);
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[0].text, "A\nC");
        assert_eq!(blocks[0].line_ids, [8, 11]);
        assert_eq!(blocks[0].bbox, Some(rect(2., 5., 66., 23.)));
        assert_eq!(rows[0].bbox, Some(tilted));
        assert_eq!(blocks[1].bbox, rows[1].bbox);
        assert_eq!(blocks[2].line_ids, [12]);
        assert_eq!(blocks[3].bbox, None);
        for (i, block) in blocks.iter().enumerate() {
            assert_eq!(block.reading_order, i as u32);
        }
        let doc = document("test", rows.to_vec(), false, Instant::now()).unwrap();
        assert!(doc.lines.iter().all(|l| l.bbox.is_none()));
        assert!(doc.blocks.iter().all(|b| b.bbox.is_none()));
        assert_eq!(doc.blocks[0].line_ids, [8, 11]);
    }

    #[test]
    fn empty_result_is_no_text() {
        assert!(matches!(
            document("empty", plain_lines("\n "), true, Instant::now()),
            Err(OcrError::NoText)
        ));
    }
}
