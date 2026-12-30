//! Two equal grids on one physical sheet. Each panel has its own saved
//! line range and anchor origins, followed by a virtual line and a reset.
use super::*;
use rjtd_core::layout_mark::line_mark::{BASE_UNIT, LineMarkDeltas, LineMarkInterval};

// A checkpoint at or before the end, followed by a virtual row and a
// reset. Check the actual stream extent before consuming either range.
pub(super) fn marked_rows(
    line: &[u8],
    flow: &DocumentTextFlow,
) -> Option<(Vec<LineMarkInterval>, usize)> {
    let text = flow.source_span();
    let (array, header) = match read_be16_at(line, 0)? {
        0x0902 => (LineMarkDeltas::short_header_0902(line)?, 14),
        0x0915 if line.starts_with(&[9, 0x15, 0, 0, 0, 1]) => (LineMarkDeltas::new(line), 18),
        _ => return None,
    };
    let n = array.complete_count()?.checked_sub(2)?;
    let split = read_be32_at(line, header - 8)? as usize;
    let (reset, 2) = array.record(n + 1)? else {
        return None;
    };
    if split == 0
        || split > n
        || text.unit_start() != BASE_UNIT
        || line.len() != header + (n + 2) * 4
        || read_be32_at(line, header - 12)? as usize != n + 2
        || read_be32_at(line, header - 4)? as usize != n + 1
        || array.record(n)? != (1, 3)
        || reset >= 0
    {
        return None;
    }
    let rows: Vec<_> = array.intervals().take(n).collect();
    if rows.len() != n || rows.last()?.unit_end != text.unit_end() {
        return None;
    }
    let extent = text.unit_end().checked_sub(BASE_UNIT)?.checked_add(2)?;
    if extent != usize::from(reset.unsigned_abs()) {
        // A one-page section can exclude a leading empty paragraph from
        // the reset. Do not relax paired checkpoints or skip visible text.
        if header != 18
            || split != n
            || !section_table::leading_blank(
                flow,
                &rows,
                extent.checked_sub(usize::from(reset.unsigned_abs()))?,
            )
        {
            return None;
        }
    }
    Some((rows, split))
}

pub(super) fn project(
    doc: &Document,
    sheet: &Sheet,
    runs: &[NativeSourceTextRun<'_>],
    marks: &[PageMarkRecordHeader],
    line: &[u8],
) -> Option<RecordedPages> {
    let source = raw_stream_bytes(doc, "/DocumentText")?;
    let flow = doc.document_text_flow()?;
    let (rows, split) = marked_rows(line, flow)?;
    let n = rows.len();
    let stride = if read_be16_at(line, 0)? == 0x0902 {
        80
    } else {
        84
    };
    if sheet.columns != 2 || n != 2 * split {
        return None;
    }
    let [2, a, b] = document_view_style_payload(doc, 0x100d)? else {
        return None;
    };
    let capacity = usize::from(u16::from_be_bytes([*a, *b]));
    let [left, right, next, ..] = marks else {
        return None;
    };
    if split > capacity
        || left.offset != 12
        || right.offset != 12 + stride
        || next.offset != 12 + 2 * stride
        || right.index != 0
        || right.flags != 0x30000
        || left.line_end as usize + 1 != split
        || right.line_start as usize != split
        || right.line_end as usize + 1 != n
        || next.index != 1
        || next.flags != 0x10000
        || next.line_start as usize != n
    {
        return None;
    }
    let width = sheet.column_width()?;
    let grid = sheet.view_grid?;
    if (u32::from(grid) * u32::from(sheet.font) / 4).abs_diff(width) > u32::from(sheet.font) {
        return None;
    }
    let resolver = crate::document_text_text_style::document_text_style_resolver(doc)?;
    let styles = spacing::style_fonts(doc)?;
    let mark = raw_stream_bytes(doc, "/PageMark")?;
    let mut slices = Vec::new();
    let mut cell = Vec::new();
    let mut y = 0u32;
    let mut anchors = Vec::new();
    let mut rules = borders::SheetRules {
        rows: Vec::with_capacity(n),
        profile: borders::RecordedRuleProfile::Paired,
        gap: sheet.pitch.checked_sub(u32::from(sheet.font))?,
    };
    for (i, row) in rows.iter().enumerate() {
        let column = i / split;
        let local = i % split;
        let x = sheet.left + (width + sheet.gap) * column as u32;
        if local == 0 {
            y = 0;
        }
        let top = sheet.top.checked_add(y)?;
        if row.flag_word & !0x8000 != if local == 0 { 3 } else { 2 }
            || y.checked_add(u32::from(sheet.font))? > sheet.body_height
            || read_be16_at(source, (row.unit_end - 1) * 2)? != 14
        {
            return None;
        }
        let mut cells = flow
            .events_overlapping(row.unit_start..row.unit_end)
            .filter(|e| e.record_class() == Some(0x30));
        let cell_record = cells.next()?;
        if cells.next().is_some() || cell_record.raw_words().get(6..8)? != [255, 0] {
            return None;
        }
        let mut ids = flow
            .events_overlapping(row.unit_start..row.unit_end)
            .filter_map(|e| e.frame_anchor_id());
        if let Some(id) = ids.next() {
            if row.flag_word & 0x8000 == 0 || ids.next().is_some() {
                return None;
            }
            anchors.push(FrameAnchor {
                parent: None,
                id,
                page: 1,
                x,
                y: top,
            });
        } else if row.flag_word & 0x8000 != 0 {
            return None;
        }
        let flow::RowKind::Grid { start, extent } = flow::project_row(
            &mut cell,
            runs,
            flow,
            row,
            sheet,
            column,
            metrics::RowOffset {
                anchor: y,
                text: y,
                font: None,
            },
        )?
        else {
            return None;
        };
        let header = flow.record_at(start)?;
        if extent != grid
            || (column == 1
                && header.raw_words() != flow.record_at(rules.rows[local].start)?.raw_words())
        {
            return None;
        }
        let mut rule = borders::RuleRow {
            page: 1,
            height: sheet.font,
            start,
            end: row.unit_end,
            left: x,
            width,
            top,
        };
        if let Some(item) = cell.pop() {
            if !cell.is_empty() {
                return None;
            }
            slices.extend(indexed::place_named(
                doc, &item, &mut rule, grid, &resolver, &styles,
            )?);
        }
        let end = y.checked_add(u32::from(rule.height))?;
        if end > sheet.body_height || (column == 1 && rule.height != rules.rows[local].height) {
            return None;
        }
        if local + 1 == split {
            let at = marks[column].offset;
            // Fixed84 has another two bytes before the last row metrics.
            let last = at + if stride == 84 { 50 } else { 48 };
            if read_be16_at(mark, at + 38)? != sheet.font
                || u32::from(read_be16_at(mark, at + 42)?) != sheet.pitch
                || read_be32_at(mark, last)? != y
                || read_be16_at(mark, last + 4)? != rule.height
            {
                return None;
            }
        }
        rules.rows.push(rule);
        y = end.checked_add(rules.gap)?;
    }
    let boxes = recorded_box_text(doc, sheet.layout, &anchors)?;
    anchors.extend(boxes.children);
    Some(RecordedPages {
        rules: Some(borders::Rules::Sheets(rules)),
        boxes: Some(boxes.pages),
        pictures: RecordedPictures::collect(doc, sheet, &anchors),
        figures: figures::collect(doc, sheet, &anchors).unwrap_or_default(),
        layout: sheet.layout,
        pages: vec![slices],
    })
}

impl DocumentCore {
    // The paired grid and its anchored boxes own the page. A thumbnail
    // already contains the letters and lines at preview resolution.
    pub(crate) fn has_paired_grid(&self) -> bool {
        self.recorded_layout
            .as_ref()
            .and_then(|layout| layout.rules.as_ref())
            .is_some_and(|r| matches!(r,borders::Rules::Sheets(s) if s.profile==borders::RecordedRuleProfile::Paired))
    }
}
