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

#[derive(Debug, Clone)]
struct VisualLine {
    text: String,
    bbox: Option<BoundingBox>,
}

fn is_cjk(c: char) -> bool {
    matches!(
        c,
        '\u{3000}'..='\u{303f}'
            | '\u{3040}'..='\u{30ff}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{ac00}'..='\u{d7af}'
            | '\u{f900}'..='\u{faff}'
            | '\u{ff00}'..='\u{ffef}'
            | '\u{20000}'..='\u{2ffff}'
    )
}

fn is_opening_punct(c: char) -> bool {
    matches!(
        c,
        '(' | '[' | '{' | '（' | '「' | '『' | '【' | '“' | '‘' | '《'
    )
}

fn is_closing_punct(c: char) -> bool {
    matches!(
        c,
        ',' | '.'
            | ':'
            | ';'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '，'
            | '。'
            | '、'
            | '：'
            | '；'
            | '！'
            | '？'
            | '）'
            | '》'
            | '」'
            | '』'
            | '】'
            | '”'
            | '’'
    )
}

fn is_ascii_word(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

fn push_same_line_fragment(
    out: &mut String,
    next: &str,
    prev_bbox: BoundingBox,
    next_bbox: BoundingBox,
) {
    let next = next.trim();
    if next.is_empty() {
        return;
    }
    if out.is_empty() {
        out.push_str(next);
        return;
    }
    let Some(prev_last) = out.chars().last() else {
        out.push_str(next);
        return;
    };
    let Some(next_first) = next.chars().next() else {
        return;
    };
    let gap = next_bbox.x - (prev_bbox.x + prev_bbox.width);
    let min_h = prev_bbox.height.min(next_bbox.height).max(1.);
    let needs_space = if prev_last.is_whitespace() || next_first.is_whitespace() {
        false
    } else if is_opening_punct(prev_last) || is_closing_punct(next_first) {
        false
    } else if is_cjk(prev_last) && is_cjk(next_first) {
        gap > 0.6 * min_h
    } else if is_cjk(prev_last) || is_cjk(next_first) {
        gap > 0.25 * min_h
    } else {
        true
    };
    if needs_space {
        out.push(' ');
    }
    out.push_str(next);
}

fn same_visual_row(row_top: f32, row_bottom: f32, row_h: f32, next: BoundingBox) -> bool {
    let min_h = row_h.min(next.height);
    let max_h = row_h.max(next.height);
    if min_h <= 0. || max_h > 2.5 * min_h {
        return false;
    }
    let overlap = row_bottom.min(next.y + next.height) - row_top.max(next.y);
    overlap >= 0.45 * min_h
}

/// 将同一视觉行内被检测器拆开的水平相邻框按从左到右重组为行。
/// 水平间距过大的框（如多栏排版或宽表格）不会被合并。
fn build_visual_lines(lines: &[OcrLine]) -> Vec<VisualLine> {
    let mut located: Vec<(&OcrLine, BoundingBox)> = Vec::new();
    let mut unlocated: Vec<VisualLine> = Vec::new();
    for line in lines {
        if let Some(bbox) = line.bbox {
            located.push((line, bbox));
        } else {
            unlocated.push(VisualLine {
                text: line.text.clone(),
                bbox: None,
            });
        }
    }
    if located.is_empty() {
        return unlocated;
    }
    located.sort_by(|(_, a), (_, b)| {
        let ay = a.y + a.height * 0.5;
        let by = b.y + b.height * 0.5;
        ay.total_cmp(&by).then_with(|| a.x.total_cmp(&b.x))
    });

    struct Row<'a> {
        items: Vec<(&'a OcrLine, BoundingBox)>,
        sum_top: f32,
        sum_bottom: f32,
        sum_height: f32,
    }
    impl<'a> Row<'a> {
        fn new(item: (&'a OcrLine, BoundingBox)) -> Self {
            let b = item.1;
            Self {
                items: vec![item],
                sum_top: b.y,
                sum_bottom: b.y + b.height,
                sum_height: b.height,
            }
        }
        fn matches(&self, b: BoundingBox) -> bool {
            let n = self.items.len() as f32;
            same_visual_row(
                self.sum_top / n,
                self.sum_bottom / n,
                self.sum_height / n,
                b,
            )
        }
        fn push(&mut self, item: (&'a OcrLine, BoundingBox)) {
            let b = item.1;
            self.items.push(item);
            self.sum_top += b.y;
            self.sum_bottom += b.y + b.height;
            self.sum_height += b.height;
        }
    }

    let mut rows: Vec<Row<'_>> = Vec::new();
    for item in located {
        if let Some(row) = rows.iter_mut().rev().find(|row| row.matches(item.1)) {
            row.push(item);
        } else {
            rows.push(Row::new(item));
        }
    }

    let mut visual = Vec::new();
    for mut row in rows {
        row.items.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x));
        let mut current_text = String::new();
        let mut current_bbox: Option<BoundingBox> = None;
        let mut prev_bbox: Option<BoundingBox> = None;
        for (line, bbox) in row.items {
            if let Some(prev) = prev_bbox {
                let gap = bbox.x - (prev.x + prev.width);
                let max_h = prev.height.max(bbox.height);
                if gap > 3.5 * max_h {
                    visual.push(VisualLine {
                        text: std::mem::take(&mut current_text),
                        bbox: current_bbox.take(),
                    });
                    current_text.push_str(line.text.trim());
                    current_bbox = Some(bbox);
                    prev_bbox = Some(bbox);
                    continue;
                }
                push_same_line_fragment(&mut current_text, &line.text, prev, bbox);
                current_bbox = current_bbox.map(|b| union(b, bbox));
            } else {
                current_text.push_str(line.text.trim());
                current_bbox = Some(bbox);
            }
            prev_bbox = Some(bbox);
        }
        if !current_text.is_empty() || current_bbox.is_some() {
            visual.push(VisualLine {
                text: current_text,
                bbox: current_bbox,
            });
        }
    }
    visual.sort_by(|a, b| match (a.bbox, b.bbox) {
        (Some(a), Some(b)) => {
            let ay = a.y + a.height * 0.5;
            let by = b.y + b.height * 0.5;
            let overlap = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
            if overlap >= 0.45 * a.height.min(b.height) {
                a.x.total_cmp(&b.x)
            } else {
                ay.total_cmp(&by).then_with(|| a.x.total_cmp(&b.x))
            }
        }
        _ => std::cmp::Ordering::Equal,
    });
    visual.extend(unlocated);
    visual
}

/// 默认文本重建：保留视觉行换行，但将同行被拆碎的检测框按水平顺序合并。
pub fn merge_same_lines(lines: &[OcrLine]) -> String {
    if lines.iter().all(|l| l.bbox.is_none()) {
        return lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
    }
    build_visual_lines(lines)
        .into_iter()
        .map(|l| l.text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn starts_new_paragraph(text: &str) -> bool {
    let s = text.trim_start();
    if s.is_empty() {
        return true;
    }
    let first = s.chars().next().unwrap();
    if matches!(
        first,
        '•' | '·' | '◦' | '▪' | '‣' | '⁃' | '①'..='⑳' | '#' | '>' | '`'
    ) {
        return true;
    }
    if matches!(first, '-' | '*' | '+' | '—' | '–')
        && s.chars().nth(1).is_some_and(char::is_whitespace)
    {
        return true;
    }
    if let Some(rest) = s.strip_prefix('(').or_else(|| s.strip_prefix('（')) {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if digits > 0
            && matches!(
                rest.chars().nth(digits),
                Some(')' | '）')
            )
        {
            return true;
        }
    }
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    if digits > 0
        && digits <= 4
        && let Some(sep) = s.chars().nth(digits)
        && matches!(sep, '.' | ')' | '、' | '）')
        && s.chars()
            .nth(digits + 1)
            .is_none_or(|c| c.is_whitespace() || sep == '、' || sep == '）')
    {
        return true;
    }
    false
}

fn ends_with_hard_break(text: &str) -> bool {
    matches!(
        text.trim_end().chars().last(),
        Some('。' | '！' | '？' | '；' | '…' | '：' | ':')
    )
}

fn ends_with_ascii_sentence_punct(text: &str) -> bool {
    matches!(text.trim_end().chars().last(), Some('.' | '!' | '?'))
}

fn join_wrapped_lines(out: &mut String, next: &str) {
    let prev = out.trim_end();
    let next = next.trim_start();
    if next.is_empty() {
        return;
    }
    if prev.is_empty() {
        out.clear();
        out.push_str(next);
        return;
    }
    let prev_len = prev.len();
    out.truncate(prev_len);
    let mut prev_chars = out.chars().rev();
    let last = prev_chars.next();
    let before_last = prev_chars.next();
    let first = next.chars().next();
    // 英文行尾断词连字符：如 "transla-" + "tion" -> "translation"。
    if last == Some('-')
        && before_last.is_some_and(|c| c.is_ascii_alphabetic())
        && first.is_some_and(|c| c.is_ascii_lowercase())
    {
        out.pop();
        out.push_str(next);
        return;
    }
    if last.is_some_and(is_ascii_word) && first.is_some_and(is_ascii_word) {
        out.push(' ');
    }
    out.push_str(next);
}

fn compatible_paragraph_geometry(prev: BoundingBox, next: BoundingBox) -> bool {
    if !same_paragraph(prev, next) {
        return false;
    }
    let min_h = prev.height.min(next.height);
    let max_h = prev.height.max(next.height);
    min_h > 0. && max_h <= 1.6 * min_h
}

/// 对纯文本执行保守的跨行段落合并，避开空行、列表项和强句末标点。
pub fn merge_paragraphs_text(text: &str) -> String {
    let mut out = String::new();
    let mut prev_line: Option<&str> = None;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            prev_line = None;
            continue;
        }
        let Some(prev) = prev_line else {
            out.push_str(trimmed);
            prev_line = Some(trimmed);
            continue;
        };
        let split = starts_new_paragraph(trimmed)
            || ends_with_hard_break(prev)
            || ends_with_ascii_sentence_punct(prev);
        if split {
            out.push('\n');
            out.push_str(trimmed);
        } else {
            join_wrapped_lines(&mut out, trimmed);
        }
        prev_line = Some(trimmed);
    }
    out
}

/// 先重组视觉行，再结合坐标与文本启发式将自动软换行合并为自然段。
/// 会避开空行、多栏留白、明显段距、字号变化、首行缩进、列表项与强句末标点。
pub fn merge_paragraphs(lines: &[OcrLine]) -> String {
    if lines.iter().all(|l| l.bbox.is_none()) {
        return merge_paragraphs_text(&merge_same_lines(lines));
    }
    let visual = build_visual_lines(lines);
    let mut blocks: Vec<Vec<usize>> = Vec::new();
    for (idx, line) in visual.iter().enumerate() {
        if let Some(bbox) = line.bbox
            && let Some(block) = blocks.iter_mut().rev().find(|b| {
                let last = visual[*b.last().unwrap()].bbox;
                last.is_some_and(|prev| compatible_paragraph_geometry(prev, bbox))
            })
        {
            block.push(idx);
        } else {
            blocks.push(vec![idx]);
        }
    }

    let mut out = String::new();
    for block in blocks {
        let (max_width, max_right) = block
            .iter()
            .filter_map(|&i| visual[i].bbox)
            .fold((0_f32, f32::NEG_INFINITY), |(w, r), b| {
                (w.max(b.width), r.max(b.x + b.width))
            });
        let mut prev_idx: Option<usize> = None;
        if !out.is_empty() {
            out.push('\n');
        }
        for idx in block {
            let line = &visual[idx];
            let text = line.text.trim();
            if text.is_empty() {
                continue;
            }
            let Some(p_idx) = prev_idx else {
                out.push_str(text);
                prev_idx = Some(idx);
                continue;
            };
            let prev = &visual[p_idx];
            let prev_text = prev.text.trim();
            let mut split = starts_new_paragraph(text) || ends_with_hard_break(prev_text);
            if !split
                && let (Some(pb), Some(nb)) = (prev.bbox, line.bbox)
            {
                let min_h = pb.height.min(nb.height).max(1.);
                let max_h = pb.height.max(nb.height).max(1.);
                let gap = nb.y - pb.y - pb.height;
                let prev_is_short = max_width > 0.
                    && pb.width < 0.72 * max_width
                    && pb.x + pb.width < max_right - 1.5 * pb.height;
                let next_is_indented =
                    nb.x - pb.x > 1.5 * min_h && !starts_new_paragraph(prev_text);
                if next_is_indented || prev_is_short {
                    split = true;
                } else if ends_with_ascii_sentence_punct(prev_text)
                    && (gap > 0.55 * max_h || prev_is_short || next_is_indented)
                {
                    split = true;
                }
            } else if !split && ends_with_ascii_sentence_punct(prev_text) {
                split = true;
            }
            if split {
                out.push('\n');
                out.push_str(text);
            } else {
                join_wrapped_lines(&mut out, text);
            }
            prev_idx = Some(idx);
        }
    }
    out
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
    let full_text = merge_same_lines(&lines);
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

    #[test]
    fn merges_same_line_fragments_and_preserves_columns_and_raw_lines() {
        let rect = |x, y, width, height| BoundingBox {
            x,
            y,
            width,
            height,
            quad: None,
        };
        let rows = [
            line(0, "Topics:", Some(rect(10., 10., 46., 14.))),
            line(1, "rust", Some(rect(66., 8., 32., 18.))),
            line(2, "windows", Some(rect(112., 8., 56., 18.))),
            line(3, "RightCol", Some(rect(320., 10., 60., 14.))),
            line(4, "Homepage:", Some(rect(10., 36., 68., 14.))),
            line(5, "保持留空。", Some(rect(86., 36., 70., 14.))),
            line(6, "支持", Some(rect(10., 60., 28., 14.))),
            line(7, "流式", Some(rect(39., 60., 28., 14.))),
        ];
        let doc = document("paddle", rows.to_vec(), true, Instant::now()).unwrap();
        assert_eq!(doc.lines.len(), 8);
        assert_eq!(doc.lines[1].text, "rust");
        assert_eq!(
            doc.full_text,
            "Topics: rust windows\nRightCol\nHomepage: 保持留空。\n支持流式"
        );
    }

    #[test]
    fn merges_soft_wrapped_paragraphs_and_keeps_list_boundaries() {
        let rect = |x, y, width, height| BoundingBox {
            x,
            y,
            width,
            height,
            quad: None,
        };
        let rows = [
            line(0, "用时 26 秒", Some(rect(10., 0., 70., 14.))),
            line(
                1,
                "已更新 FoxGloss 的 GitHub About 信息，与默认英文保持一",
                Some(rect(10., 20., 380., 14.)),
            ),
            line(2, "致：", Some(rect(10., 38., 28., 14.))),
            line(
                3,
                "• Description: Windows desktop utility built with Rust, featuring",
                Some(rect(10., 58., 390., 14.)),
            ),
            line(
                4,
                "streaming LLM translation and screenshot OCR.",
                Some(rect(22., 76., 280., 14.)),
            ),
            line(5, "• Topics:", Some(rect(10., 96., 58., 14.))),
            line(6, "rust", Some(rect(78., 94., 32., 18.))),
            line(7, "windows", Some(rect(122., 94., 58., 18.))),
            line(
                8,
                "• Homepage: 保持留空。",
                Some(rect(10., 118., 150., 14.)),
            ),
            line(
                9,
                "如需改成中文描述，随时说一声。",
                Some(rect(10., 136., 210., 14.)),
            ),
        ];
        assert_eq!(
            merge_paragraphs(&rows),
            concat!(
                "用时 26 秒\n",
                "已更新 FoxGloss 的 GitHub About 信息，与默认英文保持一致：\n",
                "• Description: Windows desktop utility built with Rust, featuring streaming LLM translation and screenshot OCR.\n",
                "• Topics: rust windows\n",
                "• Homepage: 保持留空。\n",
                "如需改成中文描述，随时说一声。",
            )
        );
    }

    #[test]
    fn merges_plain_text_and_dehyphenates_english() {
        let input = "This is a transla-\ntion test for auto\nwrap.\n\n• Item one\n• Item two";
        assert_eq!(
            merge_paragraphs_text(input),
            "This is a translation test for auto wrap.\n• Item one\n• Item two"
        );
    }
}
