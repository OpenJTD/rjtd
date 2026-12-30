//! Row-based pagination of older horizontal body text. A final sentinel,
//! blank source lines, and the saved page capacity are different things.
use super::*;
use rjtd_core::layout_mark::line_mark::{BASE_UNIT, HEADER_BYTES, LineMarkDeltas, RECORD_BYTES};

type Row = ShanaiLanLineMarkInterval;

// The row plan already validates the page break and LineMark checkpoint.
// For reporting two faces, also check the declared PaperMark prefix.
// Subsequent capacity entries may belong to an earlier save.
pub(super) fn has_two_up_paper(doc: &Document) -> bool {
    let [paper] = doc.paper_marks() else {
        return false;
    };
    let Some(entries) = paper.entries().get(..paper.header_count() as usize) else {
        return false;
    };
    paper.header_stride() == 12
        && entries.len() >= 2
        && paper.header_last_index().checked_add(1) == Some(paper.header_count())
        && entries.iter().enumerate().all(|(i, sheet)| {
            (i as u32).checked_mul(2) == Some(sheet.index())
                && (sheet.flags() == 0x20010 || (i >= 2 && sheet.flags() == 0x20000))
        })
}

pub(super) fn project(doc: &Document, sheet: &Sheet) -> Option<RecordedPages> {
    let flow = doc.document_text_flow()?;
    let runs = source_runs(doc, true)?;
    if runs.is_empty() {
        return None;
    }
    // Reject stale layout after a local edit, including deleted runs. Object
    // anchors and ruby annotations are not independent lines of body text.
    let visible = flow
        .events()
        .iter()
        .filter(|e| {
            matches!(
                e.kind(),
                DocumentTextFlowKind::Text | DocumentTextFlowKind::Inline
            )
        })
        .flat_map(|e| e.text().chars())
        .filter(|c| *c != '\n');
    if !visible.eq(runs.iter().flat_map(|r| r.3.chars())) {
        return None;
    }
    let marks = page_mark_normalized_record_headers(raw_stream_bytes(doc, "/PageMark")?);
    let first = marks.first()?;
    if first.offset != 12 || first.index != 0 || first.flags != 0x10000 || first.line_start != 0 {
        return None;
    }
    let line = raw_stream_bytes(doc, "/LineMark")?;
    if matches!(read_be16_at(line, 0)?, 0x0902 | 0x0915) {
        return paired::project(doc, sheet, &runs, &marks, line);
    }
    let end = flow.source_span().unit_end();
    let mut rows = shanai_lan_line_mark_intervals(doc);
    let indexed = flow.source_span().unit_start() != BASE_UNIT;
    let saved = rows.len();
    let partial = !indexed && rows.last()?.unit_end != end.checked_add(1)?;
    if indexed {
        indexed_rows(doc, sheet, &mut rows, line)?;
    } else {
        let declared = LineMarkDeltas::new(line).complete_count()?;
        let reset = usize::from(partial);
        if rows.first()?.flag_word & 0x0fff != 3
            || declared != saved + 1 + reset
            || usize::from(read_be16_at(line, 16)?) + reset != saved
        {
            return None;
        }
        if partial {
            recover_reset(doc, &mut rows, &marks, line, end)?;
        }
    }
    let starts: Vec<_> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.flag_word & 1 != 0 && r.unit_start < end)
        .map(|(i, _)| i)
        .collect();
    if starts.is_empty() || starts.len() > marks.len() || (sheet.columns == 2 && starts.len() != 2)
    {
        return None;
    }
    if sheet.middle.is_some() {
        return stacked::project(doc, sheet, &runs, &marks, &rows, &starts);
    }
    for (j, &start) in starts.iter().enumerate() {
        let m = marks.get(j)?;
        if m.line_start as usize != start {
            return None;
        }
        if sheet.columns == 2 && j == 1 {
            if m.index != 0 || m.flags != 0x30000 || rows[start - 1].flag_word != 0x82 {
                return None;
            }
        } else if m.index as usize != j || m.flags != 0x10000 {
            return None;
        }
        if let Some(&next) = starts.get(j + 1) {
            if (m.line_end as usize).checked_add(1)? != next
                && !(partial && start == saved && m.line_end == m.line_start)
            {
                return None;
            }
        } else if (m.line_end as usize) < rows.len() - 1 {
            return None;
        }
    }
    let report = read_be16_at(line, 0)? == 0x0908
        && matches!(
            document_view_style_payload(doc, 0x1002)?,
            [0, 0xd8, _, _, _, _, _, _, _, _, 0x41, ..]
        );
    let mixed_form = sheet.columns == 1 && matches!(read_be16_at(line, 0)?, 0x0909 | 0x0914);
    if mixed_form {
        let [2, hi, lo] = document_view_style_payload(doc, 0x100d)? else {
            return None;
        };
        let capacity = usize::from(u16::from_be_bytes([*hi, *lo]));
        let (reset, flags) = LineMarkDeltas::new(line).record(rows.len())?;
        if starts.len() != 1
            || rows.len() + 1 != capacity
            || rows.last()?.delta() != 1
            || rows.last()?.unit_start != end
            || rows.last()?.flag_word != 2
            || reset >= 0
            || flags != 3
            || first.line_end as usize + 1 != rows.len()
            || usize::from(read_be16_at(line, 12)?) != rows.len()
            || marks.get(1)?.line_start as usize != rows.len()
            || sheet.view_grid.is_none()
            || !flow
                .events()
                .iter()
                .any(|e| e.table_row_header_fields(0).is_some())
        {
            return None;
        }
    }
    let checkpoint = usize::from(read_be16_at(line, 12)?);
    if report {
        // The checkpoint may follow several saved pages. Require every
        // physical range to agree and the final page to fit its capacity.
        let [2, hi, lo] = document_view_style_payload(doc, 0x100d)? else {
            return None;
        };
        let capacity = usize::from(u16::from_be_bytes([*hi, *lo]));
        if starts.len() < 2
            || !starts.contains(&checkpoint)
            || partial
            || indexed
            || !matches!(
                LineMarkDeltas::new(line).record(rows.len()),
                Some((i16::MIN..=-1, 2))
            )
            || marks[..starts.len()].iter().any(|m| {
                m.line_end
                    .checked_sub(m.line_start)
                    .is_none_or(|n| n as usize >= capacity)
            })
            || flow.events().iter().any(|e| {
                !matches!(
                    e.kind(),
                    DocumentTextFlowKind::Text | DocumentTextFlowKind::Record
                ) || e.record_class().is_some_and(|class| class != 0x10)
            })
        {
            return None;
        }
    } else if starts.len() > 1 && starts[1] != checkpoint {
        return None;
    }
    // Do not take over the existing one-page object and table projectors
    // without an independent reason to use a physical line plan.
    let require_frames = !mixed_form
        && starts.len() == 1
        && read_be16_at(line, 0)? != 0x0906
        && !rows.iter().any(|r| r.flag_word & 0x1000 != 0)
        && !matches!(
            document_view_style_payload(doc, 0x1002)?.get(..2)?,
            [0, 0xb8 | 0xd8]
        );
    if require_frames {
        let [3, 0, a, b] = document_view_style_payload(doc, 0x100d)? else {
            return None;
        };
        let capacity = u32::from(u16::from_be_bytes([*a, *b]));
        let extent = first.line_end.checked_add(1)?;
        if raw_stream_bytes(doc, LAYOUT_BOX_TEXT_PATH).is_none()
            || read_be16_at(line, 0)? != 0x0908
            || (extent as usize != rows.len() && capacity != extent)
        {
            return None;
        }
    }
    let mut pages = vec![];
    let mut anchors = Vec::new();
    let grid = indexed
        .then(|| metrics::indexed_grid(doc, sheet, &rows, &marks, &starts))
        .flatten();
    let (offsets, mut rules) = match grid {
        Some((offsets, rules)) => (offsets, Some(rules)),
        None => (
            metrics::row_offsets(doc, sheet, &rows, &marks, &starts)?,
            None,
        ),
    };
    let width = sheet.column_width()?;
    let source = raw_stream_bytes(doc, "/DocumentText")?;
    let mut form_rows = Vec::new();
    let named = if sheet.columns == 1 && rules.is_none() && offsets.iter().any(|o| o.font.is_some())
    {
        named::Styles::read(doc)
    } else {
        None
    };
    for (j, &start) in starts.iter().enumerate() {
        let column = j % sheet.columns;
        let x = sheet.left + (width + sheet.gap) * column as u32;
        let stop = starts.get(j + 1).copied().unwrap_or(rows.len());
        if j % sheet.columns == 0 {
            pages.push(Vec::new());
        }
        let mut insets = None;
        let mut style = None;
        for (i, row) in rows[start..stop].iter().enumerate() {
            if row.unit_start == end {
                continue;
            }
            if !(matches!(row.flag_word & !0x9000, 0 | 2 | 3 | 0x82)
                || indexed && row.flag_word == 0x802
                || report && row.flag_word == 1)
            {
                return None;
            }
            let split = sheet.columns == 2 && j == 0 && start + i + 1 == stop;
            if split {
                if row.delta() != 1
                    || !flow
                        .events_overlapping(row.unit_start..row.unit_end)
                        .any(|e| e.code() == Some(12))
                {
                    return None;
                }
                continue;
            }
            if row.flag_word == 0x82 {
                return None;
            }
            let offset = offsets[start + i];
            for event in flow.events_overlapping(row.unit_start..row.unit_end) {
                if let Some(id) = event.frame_anchor_id() {
                    anchors.push(FrameAnchor {
                        parent: None,
                        id,
                        page: pages.len(),
                        x,
                        y: sheet.top.checked_add(offset.anchor)?,
                    });
                }
            }
            let page = pages.last_mut()?;
            let before = page.len();
            let kind = project_row(page, &runs, flow, row, sheet, column, offset)?;
            if row.flag_word & 2 != 0 {
                let header = flow.record_at(row.unit_start);
                insets = header.and_then(typography::Insets::read);
                style = named.as_ref().and_then(|s| s.paragraph(header?));
            }
            if offset.font.is_some()
                && sheet.columns == 1
                && matches!(kind, RowKind::Body)
                && let Some(insets) = insets
                && let [line] = &mut page[before..]
            {
                insets.apply(doc, sheet, line, row.flag_word & 2 != 0);
            }
            if let (Some(styles), Some(style), Some(_), RowKind::Body, [line]) =
                (&named, style, offset.font, &kind, &page[before..])
                && let Some(parts) = styles.line(doc, sheet, *row, line, style)
            {
                page.truncate(before);
                page.extend(parts);
            }
            if mixed_form && matches!(kind, RowKind::OtherCells) {
                return None;
            }
            if mixed_form && let RowKind::Grid { start, extent } = kind {
                if Some(extent) != sheet.view_grid
                    || read_be16_at(source, row.unit_end.checked_sub(1)?.checked_mul(2)?)? != 14
                {
                    return None;
                }
                form_rows.push(borders::RuleRow {
                    page: 1,
                    height: sheet.font,
                    start,
                    end: row.unit_end,
                    left: sheet.left,
                    width,
                    top: sheet.top.checked_add(offset.text)?,
                });
            }
        }
    }
    if let Some(grid) = &rules {
        obstacles::wrap(doc, sheet, &anchors, &mut pages);
        indexed::refine(doc, sheet, grid, &mut pages);
    } else if sheet.columns == 1 {
        if let Some(labels) = formulas::labels(doc, sheet, &anchors, &marks, &pages) {
            for (index, slot) in labels {
                pages[0][index].slot = slot;
            }
        }
        metrics::wrap_body(doc, sheet, &anchors, &mut pages);
        if partial
            && !anchors.iter().any(|a| a.page == 1)
            && let Some(page) = pages.first_mut()
            && let Some(heading) = typography::heading(doc, sheet, &marks, &rows[..saved], page)
        {
            for line in &mut page[2..] {
                line.slot.top -= sheet.pitch;
            }
            page.splice(..2, heading);
        }
    }
    if mixed_form {
        rules = Some(borders::SheetRules {
            rows: form_rows,
            profile: borders::RecordedRuleProfile::Form,
            gap: sheet.pitch - u32::from(sheet.font),
        });
    }
    let boxes = recorded_box_text(doc, sheet.layout, &anchors).map(|boxes| {
        anchors.extend(boxes.children);
        boxes.pages
    });
    let pictures = RecordedPictures::collect(doc, sheet, &anchors);
    if require_frames && boxes.is_none() {
        return None;
    }
    Some(RecordedPages {
        rules: rules.map(borders::Rules::Sheets),
        boxes,
        pictures,
        figures: figures::collect(doc, sheet, &anchors).unwrap_or_default(),
        layout: sheet.layout,
        pages,
    })
}

// The deltas on these grids refer to concatenated text, whereas run
// spans address the physical stream. Skip the style tails between
// segments without changing the physical addresses of the visible runs.
fn indexed_rows(doc: &Document, sheet: &Sheet, rows: &mut Vec<Row>, line: &[u8]) -> Option<()> {
    let data = raw_stream_bytes(doc, "/DocumentText")?;
    let spans = ordered_qlst_spans(data)?;
    let flow = doc.document_text_flow()?;
    let grid = sheet.view_grid?;
    if sheet.columns != 1
        || read_be16_at(line, 0)? != 0x908
        || rows.first()?.flag_word != 3
        || LineMarkDeltas::new(line).complete_count()? != rows.len()
        || usize::from(read_be16_at(line, 16)?) + 1 != rows.len()
    {
        return None;
    }
    for pair in spans.windows(2) {
        let a = pair[0].unit_end();
        let b = pair[1].unit_start();
        // A split frame or stale fallback text in the gap must disqualify
        // this grid profile. Its split rows require plain text seams.
        let mut events = flow.events_overlapping(a - 1..b + 1);
        let before = events.next()?;
        let gap = events.next()?;
        let after = events.next()?;
        if before.kind() != DocumentTextFlowKind::Text
            || before.unit_end() != a
            || gap.kind() != DocumentTextFlowKind::Opaque
            || after.kind() != DocumentTextFlowKind::Text
            || after.unit_start() != b
            || events.next().is_some()
        {
            return None;
        }
    }
    let tail = rows.pop()?;
    let sentinel = rows.pop()?;
    let units: usize = spans.iter().map(|s| s.unit_end() - s.unit_start()).sum();
    if sentinel.delta() != 1
        || sentinel.flag_word != 3
        || sentinel.unit_start != BASE_UNIT + units
        || tail.unit_end != BASE_UNIT + usize::from(u16::MAX)
        || tail.flag_word != 2
    {
        return None;
    }
    physical_rows(rows, &spans)?;
    for row in rows {
        let mut headers = flow
            .events_overlapping(row.unit_start..row.unit_end)
            .filter_map(|e| e.table_row_header_fields(0));
        if headers.next()?[0] != grid
            || headers.next().is_some()
            || read_be16_at(data, row.unit_end * 2 - 2)? != 14
        {
            return None;
        }
    }
    Some(())
}

// A negative delta can reset the accumulated position to -1. Keep this
// recovery local: the general LineMark reader must still stop there.
fn recover_reset(
    doc: &Document,
    rows: &mut Vec<Row>,
    marks: &[PageMarkRecordHeader],
    line: &[u8],
    end: usize,
) -> Option<()> {
    let prefix = rows.len();
    let cursor = rows.last()?.unit_end;
    let (reset, flags) = LineMarkDeltas::new(line).record(prefix)?;
    let next = marks.get(1)?;
    if flags != 3
        || reset >= 0
        || usize::from(reset.unsigned_abs()) != cursor - BASE_UNIT + 1
        || marks[0].line_end as usize + 1 != prefix
        || next.line_start as usize != prefix
        || next.line_end != next.line_start
        || next.index != 1
        || next.flags != 0x10000
        || cursor >= end
    {
        return None;
    }
    let text = raw_stream_bytes(doc, "/DocumentText")?;
    let suffix = text.get(cursor * 2..end * 2)?;
    if suffix.as_chunks::<2>().0.iter().all(|w| *w == [0, 10]) {
        // A saved empty page must still own actual paragraph breaks.
        if LineMarkDeltas::new(line).record(prefix + 1)?.0 != 0 {
            return None;
        }
        rows.push(Row {
            unit_start: cursor,
            unit_end: end + 1,
            record_index: prefix,
            flag_word: 3,
        });
        return Some(());
    }
    // Some saves retain a continuation after a reset. Admit it only when
    // a third page independently fixes the stride and the complete extent
    // closes with another reset. Never scan for a convenient tail.
    let third = marks.get(2)?;
    let stop = prefix.checked_mul(3)?;
    if third.line_start as usize != prefix * 2
        || third.line_end as usize != stop - 1
        || third.index != 2
        || third.flags != 0x10000
        || next.offset != 96
        || third.offset != 180
        || stop >= LineMarkDeltas::new(line).capacity()
    {
        return None;
    }
    let mut offset = cursor;
    for i in prefix + 1..=stop {
        let at = HEADER_BYTES + i * RECORD_BYTES;
        let delta = read_be16_at(line, at)? as i16;
        let flag = read_be16_at(line, at + 2)?;
        if i == stop {
            if offset != end + 1
                || delta >= 0
                || usize::from(delta.unsigned_abs()) != offset - BASE_UNIT + 1
                || flag != 3
            {
                return None;
            }
            break;
        }
        if delta <= 0 || !matches!(flag, 0 | 2 | 3 | 0x8002) || (flag == 3) != (i == prefix * 2) {
            return None;
        }
        let to = if i == prefix + 1 {
            BASE_UNIT + delta as usize - 1
        } else {
            offset + delta as usize
        };
        if to <= offset || to > end + 1 {
            return None;
        }
        if i == prefix + 1 {
            // The first absolute end spans the reset and its successor.
            // Recover the lost split only for two complete, nonempty lines
            // after the leading paragraph separator.
            let units = text.get(offset * 2..to * 2)?.as_chunks::<2>().0;
            let inner = units.strip_prefix(&[[0, 10]])?.strip_suffix(&[[0, 10]])?;
            let second = inner.iter().position(|w| *w == [0, 10])?;
            if second == 0
                || second + 1 == inner.len()
                || inner
                    .iter()
                    .enumerate()
                    .any(|(i, w)| i != second && u16::from_be_bytes(*w) < 32)
            {
                return None;
            }
            let mid = offset + second + 2;
            rows.push(Row {
                unit_start: offset,
                unit_end: mid,
                record_index: prefix,
                flag_word: 3,
            });
            offset = mid;
        }
        rows.push(Row {
            unit_start: offset,
            unit_end: to,
            record_index: i,
            flag_word: flag,
        });
        offset = to;
    }
    Some(())
}

// A row may begin with frame anchors. Keep the physical 008f address
// found by the cell pass for border styles and geometry.
pub(super) enum RowKind {
    Body,
    // Some older paragraphs prefix cell geometry with other items.
    // Their text can still use the existing full-width placement.
    OtherCells,
    Grid { start: usize, extent: u16 },
}

pub(super) fn project_row(
    out: &mut Vec<Slice>,
    runs: &[NativeSourceTextRun<'_>],
    flow: &DocumentTextFlow,
    row: &Row,
    sheet: &Sheet,
    column: usize,
    metrics: metrics::RowOffset,
) -> Option<RowKind> {
    let top = metrics.text;
    let mut cells = Vec::new();
    let mut grid = None;
    for event in flow.events_overlapping(row.unit_start..row.unit_end) {
        match event.kind() {
            DocumentTextFlowKind::Record
                if event.unit_start() < row.unit_start || event.unit_end() > row.unit_end =>
            {
                return None;
            }
            DocumentTextFlowKind::Record => match event.record_class()? {
                0x10 => {
                    if let Some(fields) = event.table_row_header_fields(0) {
                        if !cells.is_empty()
                            || grid.replace((event.unit_start(), fields[0])).is_some()
                        {
                            return None;
                        }
                    } else if event.verified_row_words().is_none() && !event.empty_row_header() {
                        return None;
                    }
                }
                0x30 => {
                    let [_, _, _, _, left, right, 1 | 255, _, _, _, _, _] = event.raw_words()
                    else {
                        return None;
                    };
                    if left > right || cells.last().is_some_and(|&(_, _, prev)| prev > *left) {
                        return None;
                    }
                    cells.push((event.unit_end(), *left, *right));
                }
                0 => {}
                _ => return None,
            },
            DocumentTextFlowKind::Control if !matches!(event.code(), Some(14 | 28)) => return None,
            _ => {}
        }
    }
    // A standalone 0024 in a full-width paragraph places the line within
    // the body. Do not infer alignment from another item's payload or from
    // a cell, column, or partial paragraph.
    let align = if grid.is_none() && sheet.columns == 1 && row.flag_word & 2 != 0 {
        flow.record_at(row.unit_start)
            .and_then(|r| r.verified_row_words())
            .and_then(|r| match r {
                [28, 16, 13, 0, 0x24, 1, a @ (1 | 2), 65535, 0, 13, 0, 16, 31] => Some(*a),
                _ => None,
            })
    } else {
        None
    };
    let mut columns = 0usize;
    let first = runs.partition_point(|r| r.2.unit_end() <= row.unit_start);
    let initial = out.len();
    let mut last_cell = None;
    for (para, offset, span, text) in runs[first..]
        .iter()
        .take_while(|r| r.2.unit_start() < row.unit_end)
    {
        let from = span.unit_start().max(row.unit_start);
        let to = span.unit_end().min(row.unit_end);
        if from >= to {
            continue;
        }
        let start = offset + char_offset_at_utf16_unit(text, from - span.unit_start())?;
        let end = offset + char_offset_at_utf16_unit(text, to - span.unit_start())?;
        if align.is_some() {
            columns = columns.checked_add(text_display_column_width(&text_by_char_range(
                text,
                start - offset,
                end - offset,
            )))?;
        }
        let cell = cells.partition_point(|c| c.0 <= from);
        if last_cell == Some(cell) {
            let prev = out.last_mut()?;
            if prev.paragraph != *para || prev.end != start {
                return None;
            }
            prev.end = end;
            continue;
        }
        let mut slot = if let Some((_, grid)) = grid {
            let (_, left, right) = *cells.get(cell.checked_sub(1)?)?;
            sheet.slot(column, top, grid, left, right)?
        } else {
            if out.len() != initial {
                return None;
            }
            let width = sheet.column_width()?;
            if top.checked_add(u32::from(sheet.font))? > sheet.body_height {
                return None;
            }
            RecordedSlot {
                x: sheet.left + column as u32 * (width + sheet.gap),
                top: sheet.top + top,
                width,
                font: sheet.font,
                kind: SlotKind::Flow,
                advance: None,
            }
        };
        if let Some(font) = metrics.font {
            slot.font = font;
        }
        last_cell = Some(cell);
        out.push(Slice {
            paragraph: *para,
            start,
            end,
            slot,
        });
    }
    if let Some(code) = align
        && let Some(line) = out.get_mut(initial)
    {
        let slot = &mut line.slot;
        let used = if metrics.font.is_some()
            && let Some(w) = typography::grid_width(sheet, slot.font, columns)
        {
            w
        } else {
            u32::try_from(columns)
                .ok()?
                .checked_mul(u32::from(slot.font))?
                / 2
        };
        let shift = slot.width.saturating_sub(used) * u32::from(code) / 2;
        slot.x += shift;
        slot.width -= shift;
    }
    Some(match grid {
        Some((start, extent)) => RowKind::Grid { start, extent },
        None if !cells.is_empty() => RowKind::OtherCells,
        None => RowKind::Body,
    })
}
