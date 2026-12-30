//! Two horizontal faces above one another on one sheet. Unlike left/right
//! panels there is no break character between the two full-width ranges.
use super::*;
use rjtd_core::layout_mark::line_mark::{BASE_UNIT, LineMarkDeltas};

pub(super) fn project(
    doc: &Document,
    sheet: &Sheet,
    runs: &[NativeSourceTextRun<'_>],
    marks: &[PageMarkRecordHeader],
    rows: &[ShanaiLanLineMarkInterval],
    starts: &[usize],
) -> Option<RecordedPages> {
    let flow = doc.document_text_flow()?;
    let line = raw_stream_bytes(doc, "/LineMark")?;
    let [0, split] = *starts else { return None };
    let [2, a, b] = document_view_style_payload(doc, 0x100d)? else {
        return None;
    };
    let capacity = usize::from(u16::from_be_bytes([*a, *b]));
    let (sentinel, body) = rows.split_last()?;
    let middle = sheet.middle?;
    let bottom = middle.checked_add(sheet.gap / 2)?;
    let height = middle.checked_sub(sheet.gap / 2)?.checked_sub(sheet.top)?;
    if flow.source_span().unit_start() != BASE_UNIT
        || !flow::has_two_up_paper(doc)
        || !sheet.gap.is_multiple_of(2)
        || sheet.body_height != 2 * height + sheet.gap
        || height / sheet.pitch != capacity as u32
        || split != capacity
        || !(1..=capacity).contains(&body.len().checked_sub(split)?)
        || read_be32_at(line, 10)? as usize != body.len()
        || sentinel.unit_start != flow.source_span().unit_end()
        || sentinel.flag_word != 3
        || sentinel.delta() != 1
        || LineMarkDeltas::new(line).record(rows.len())? != (0, 2)
        || marks.get(2)?.index != 1
        || marks[2].line_start as usize != body.len()
    {
        return None;
    }
    let resolver = crate::document_text_text_style::document_text_style_resolver(doc)?;
    let font = document_view_style_payload(doc, 0x1006)?;
    if font.len() != 20
        || !font.starts_with(&[0x1f, 0, 0])
        || read_be16_at(font, 3)? != sheet.font
        || read_be16_at(font, 16)? != 0x187
    {
        return None;
    }
    let tracking = read_be16_at(font, 16)?;
    let mut lines = Vec::new();
    let mut anchors = Vec::new();
    for (j, (start, stop, origin)) in [(0, split, sheet.top), (split, body.len(), bottom)]
        .into_iter()
        .enumerate()
    {
        let m = marks.get(j)?;
        if m.index != 0
            || m.flags != [0x10000, 0x30000][j]
            || m.line_start as usize != start
            || m.line_end as usize != stop - 1
        {
            return None;
        }
        let saved = metrics::endpoint(doc, sheet, marks, j)?;
        let panel = body.get(start..stop)?;
        let sizes = spacing::absolute_lines(doc, sheet, panel, saved.first_font, saved.last_top)?;
        let mut top = 0u32;
        for (row, size) in panel.iter().zip(sizes) {
            if !matches!(row.flag_word, 0 | 2 | 3 | 0x8002)
                || top.checked_add(u32::from(size.font))? > height
            {
                return None;
            }
            let y = origin.checked_add(top)?;
            for event in flow.events_overlapping(row.unit_start..row.unit_end) {
                if let Some(id) = event.frame_anchor_id() {
                    anchors.push(FrameAnchor {
                        parent: None,
                        id,
                        page: 1,
                        x: sheet.left,
                        y,
                    });
                }
            }
            let text = y.checked_sub(sheet.top)?;
            let offset = metrics::RowOffset {
                text,
                anchor: text,
                font: None,
            };
            let before = lines.len();
            if !matches!(
                flow::project_row(&mut lines, runs, flow, row, sheet, 0, offset)?,
                flow::RowKind::Body
            ) {
                return None;
            }
            if lines.len() != before {
                let mut line = lines.pop()?;
                if let Some(words) = flow
                    .record_at(row.unit_start)
                    .and_then(|r| r.verified_row_words())
                {
                    let [
                        28,
                        16,
                        17,
                        0,
                        0x26,
                        5,
                        1,
                        a,
                        0,
                        b,
                        0,
                        65535,
                        0,
                        17,
                        0,
                        16,
                        31,
                    ] = words
                    else {
                        return None;
                    };
                    if a != b {
                        return None;
                    }
                    line.slot.x = line.slot.x.checked_add(u32::from(*a))?;
                    line.slot.width = line.slot.width.checked_sub(u32::from(*a))?;
                }
                lines.extend(indexed::tracked(
                    doc, &resolver, &line, size.font, tracking,
                )?);
            }
            top = top.checked_add(size.advance)?;
        }
    }
    let boxes = recorded_box_text(doc, sheet.layout, &anchors)?;
    anchors.extend(boxes.children);
    let pictures = RecordedPictures::collect(doc, sheet, &anchors);
    Some(RecordedPages {
        pages: vec![lines],
        boxes: Some(boxes.pages),
        pictures,
        figures: figures::collect(doc, sheet, &anchors).unwrap_or_default(),
        layout: sheet.layout,
        rules: None,
    })
}
