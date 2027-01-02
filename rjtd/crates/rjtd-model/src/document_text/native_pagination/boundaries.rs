//! Bind native page and row boundaries to verified source character ranges.
use super::{
    fallback::{Breaks, GridRow, RowGrid},
    profile, saved,
    source::source_runs,
};
use crate::*;
use rjtd_core::layout_mark::line_mark::{BASE_UNIT, LineMarkDeltas};
// A terminal-only row may start another capacity page. It has no source
// units and cannot by itself supply a page break.
fn body_starts(
    line: &[u8],
    page: &[u8],
    paper: &[u8],
    flow: &DocumentTextFlow,
) -> Option<(Vec<usize>, bool)> {
    let end = flow.source_span().unit_end();
    let (deltas, offset) = match read_be16_at(line, 0)? {
        0x0902 => (LineMarkDeltas::short_header_0902(line)?, 2),
        0x0905 | 0x0906 | 0x0908 | 0x0909 | 0x090e | 0x090f | 0x0912 | 0x0914 | 0x0915
            if read_be32_at(line, 2)? == 1 =>
        {
            (LineMarkDeltas::new(line), 6)
        }
        _ => return None,
    };
    let count = deltas.complete_count()?;
    if read_be32_at(line, offset)? as usize != count
        || read_be32_at(page, 4)? != 16
        || read_be32_at(paper, 4)? != 12
    {
        return None;
    }
    let used = read_be32_at(line, offset + 8)? as usize;
    let rows = match count.checked_sub(used)? {
        1 if matches!(deltas.record(used)?, (..=0, 2 | 3)) => used,
        // Some table bodies end at a row separator. Admit the shorter
        // reset only when it reaches the exact physical end of the body.
        3 if matches!(deltas.record(used + 1)?, (..=-1, 3)) && deltas.record(used + 2)?.0 == 0 => {
            used + 1
        }
        _ => return None,
    };
    let marks = page_mark_normalized_record_headers(page);
    let mut starts = Vec::new();
    let mut covered = BASE_UNIT;
    let mut seen = 0;
    let mut last_start = BASE_UNIT;
    for row in deltas.intervals().take(rows) {
        if row.flag_word & 1 != 0 && row.unit_start < end {
            let i = starts.len();
            let mark = marks.get(i)?;
            let sheet = 12 + i * 8;
            if mark.index as usize != i
                || !matches!(mark.flags >> 16, 1 | 5)
                || mark.line_start as usize != row.record_index
                || (i == 0 && mark.offset != 12)
                || (i > 0 && marks[i - 1].line_end as usize + 1 != row.record_index)
                || read_be32_at(paper, sheet)? as usize != i
                || !matches!(read_be32_at(paper, sheet + 4)?, 0x10000 | 0x10010)
            {
                return None;
            }
            starts.push(row.unit_start);
        }
        last_start = row.unit_start;
        covered = row.unit_end;
        seen += 1;
    }
    if seen != rows || rows == 0 || starts.is_empty() {
        return None;
    }
    if rows == used {
        if covered != end.checked_add(1)? {
            return None;
        }
    } else {
        let reset = usize::from(deltas.record(rows)?.0.unsigned_abs());
        let units = covered.checked_sub(BASE_UNIT)?;
        if covered == end {
            // A closed table may stop immediately after the cell delimiter.
            // Both reset conventions require a complete final row, its
            // matching PageMark range and no unconsumed source units.
            if flow
                .events()
                .last()
                .is_none_or(|event| event.code() != Some(14))
                || marks[starts.len() - 1].line_end as usize + 1 != rows
            {
                return None;
            }
            if reset != units + 1 {
                let header = flow.record_at(last_start)?;
                if read_be16_at(line, 0)? != 0x909
                    || reset + 1 != units
                    || header.table_row_header_fields(0).is_none()
                    || !flow.events().iter().rev().nth(1).is_some_and(|e| {
                        e.record_class() == Some(48)
                            && e.unit_start() == header.unit_end()
                            && e.unit_end() + 1 == end
                    })
                {
                    return None;
                }
            }
        } else if covered < end
            && reset == units + 1
            && starts.len() == 1
            && flow.record_at(covered)?.record_class() == Some(16)
        {
            let second = marks.get(1)?;
            if marks.first()?.line_end as usize + 1 != rows
                || second.index != 1
                || second.flags != 0x10000
                || second.line_start as usize != rows
                || second.line_end != second.line_start
                || read_be32_at(paper, 20)? != 1
                || !matches!(read_be32_at(paper, 24)?, 0x10000 | 0x10010)
            {
                return None;
            }
            starts.push(covered);
        } else {
            return None;
        }
    }
    if starts.len() < 2
        || starts.first() != Some(&BASE_UNIT)
        || starts.len() > read_be32_at(page, 0)? as usize
        || starts.len() > read_be32_at(paper, 0)? as usize
        || marks[starts.len() - 1].line_end as usize + 1 < rows - usize::from(last_start == end)
    {
        return None;
    }
    Some((starts, covered < end))
}

pub(crate) fn has_recorded_breaks(doc: &Document) -> bool {
    recorded_breaks(doc, &projected_page_breaks(doc)).is_some()
}

pub(super) fn recorded_breaks(doc: &Document, explicit: &Breaks) -> Option<(Breaks, bool)> {
    let flow = doc.document_text_flow()?;
    let raw = document_text_raw_stream(doc)?;
    let end = flow.source_span().unit_end();
    if flow.source_span().unit_start() != BASE_UNIT
        || raw.get(20..28)? != b"TextV.01"
        || read_be32_at(raw, 28)? as usize != end - BASE_UNIT
    {
        return None;
    }
    let (starts, partial) = body_starts(
        raw_stream_bytes(doc, "/LineMark")?,
        raw_stream_bytes(doc, "/PageMark")?,
        raw_stream_bytes(doc, "/PaperMark")?,
        flow,
    )?;
    let runs = source_runs(doc, true)?;
    saved::checked_visible_units(flow, &runs)?;
    // Empty-body forms need independent frame placement on each sheet.
    let (_, _, ink_span, ink_text) = runs.iter().rev().find(|r| !r.3.trim().is_empty())?;
    let ink_end = ink_span.unit_start() + ink_text.trim_end().encode_utf16().count();
    let mut char_at = saved::sequential_offsets();
    // A paragraph header at a sheet boundary independently anchors the
    // saved partition when other cuts pass through styled literals.
    let anchored = starts.iter().skip(1).any(|&unit| {
        flow.record_at(unit)
            .is_some_and(|e| e.verified_row_words().is_some())
    });
    let mut previous_run = None;
    let mut pitch = None;
    let mut breaks = Breaks::new();
    let mut blank = false;
    for &start in starts.iter().skip(1) {
        let at = flow.events().partition_point(|e| e.unit_end() <= start);
        let event = flow.events().get(at)?;
        if start != event.unit_start() && event.kind() != DocumentTextFlowKind::Text {
            return None;
        }
        let idx = runs.partition_point(|r| r.2.unit_start() < start);
        let (para, offset, span, text) = runs.get(idx.checked_sub(1)?)?;
        let split = start.min(span.unit_end()) - span.unit_start();
        if previous_run != Some(idx) {
            char_at(text, 0)?;
            previous_run = Some(idx);
        }
        let chars = char_at(text, split)?;
        let pos = offset + chars;
        if !anchored
            && start > event.unit_start()
            && event.kind() == DocumentTextFlowKind::Text
            && !matches!(read_be16_at(raw, start * 2)?, 10 | 13)
            && flow.events()[at + 1..]
                .iter()
                .take_while(|e| {
                    e.kind() != DocumentTextFlowKind::Text && e.record_class() != Some(16)
                })
                .any(|e| e.kind() == DocumentTextFlowKind::Opaque)
        {
            // A literal split leading into an unresolved inline group
            // cannot establish which page owns that group.
            return None;
        }
        if start >= ink_end && (idx < runs.len() || start < span.unit_end()) {
            // Padding alone cannot carry a page. A final literal may
            // contain real blank lines with indentation, already present
            // in the paragraph list.
            if Some(&start) != starts.last()
                || at + 1 != flow.events().len()
                || event.kind() != DocumentTextFlowKind::Text
                || doc
                    .metadata()
                    .saved_logical_page_count_candidate()
                    .is_none()
                || !raw
                    .get(start * 2..end * 2)?
                    .as_chunks::<2>()
                    .0
                    .contains(&[0, 10])
            {
                return None;
            }
        }
        if start >= span.unit_end() && idx == runs.len() {
            // A trailing break cannot create a sheet on its own.
            if Some(&start) != starts.last()
                || doc
                    .metadata()
                    .saved_logical_page_count_candidate()
                    .is_none()
                || !flow.events()[at..]
                    .iter()
                    .all(|e| blank_event(e, raw, start))
            {
                return None;
            }
            blank = *para + 1 == doc.blocks().len();
        } else if let Some(format) = event
            .verified_row_words()
            .and_then(JtdParagraphFormat::from_record)
            && let JtdLineSpacing::FixedMm100(step) = format.line
            && pitch.replace(step).is_some_and(|prev| prev != step)
        {
            // A single fallback line metric cannot account for different
            // fixed pitches at the starts of successive body pages.
            return None;
        }
        let offsets = breaks.entry(*para).or_default();
        if offsets.last().is_some_and(|&p| p >= pos) {
            return None;
        }
        offsets.push(pos);
    }
    // A form feed projected onto character zero of the next paragraph
    // describes the same cut as the end of the preceding paragraph.
    let (last_para, last_offset, _, last_text) = runs.last()?;
    let last = (*last_para, last_offset + last_text.chars().count());
    for (&para, values) in explicit {
        for &v in values {
            let key = if v == 0 {
                let prev = para.checked_sub(1)?;
                (
                    prev,
                    paragraph_by_index(doc, prev)?
                        .visible_text_fragments()
                        .map(|v| v.chars().count())
                        .sum(),
                )
            } else {
                (para, v)
            };
            if key == last
                || breaks
                    .get(&key.0)
                    .is_some_and(|b| b.binary_search(&key.1).is_ok())
            {
                continue;
            }
            // For a corroborated partial prefix use only independently
            // encoded hard breaks in the remaining body.
            let (&previous, offsets) = breaks.last_key_value()?;
            if !partial || key <= (previous, *offsets.last()?) || key >= last {
                return None;
            }
            breaks.entry(key.0).or_default().push(key.1);
        }
    }
    let pages = 1 + breaks.values().map(Vec::len).sum::<usize>();
    if doc
        .metadata()
        .saved_logical_page_count_candidate()
        .is_some_and(|n| n as usize != pages)
    {
        return None;
    }
    Some((breaks, blank))
}

fn blank_event(event: &DocumentTextFlowEvent, raw: &[u8], start: usize) -> bool {
    match event.kind() {
        DocumentTextFlowKind::Text => raw
            .get(event.unit_start().max(start) * 2..event.unit_end() * 2)
            .is_some_and(|data| data.as_chunks::<2>().0.iter().all(|w| matches!(w, [0, 10 | 13]))),
        DocumentTextFlowKind::Record => {
            event.empty_row_header() || event.verified_row_words().is_some_and(|words| {
                JtdParagraphFormat::from_record(words).is_some()
                    || matches!(words, [_, _, _, _, 0x20, 4, 8, a, 8, b, 0x26, 5, 0, _, _, _, _, _, _, _, _, _, _] if a == b && *a != 0)
            })
        }
        _ => false,
    }
}

// Recover vertical positions only for whole fixed-pitch pages. The saved
// final baseline displacement must account for every physical interval.
pub(super) fn row_grid(doc: &Document, layout: PageLayout, expected: usize) -> Option<RowGrid> {
    let line = raw_stream_bytes(doc, "/LineMark")?;
    let page = raw_stream_bytes(doc, "/PageMark")?;
    if read_be16_at(line, 0)? != 0x0912
        || !layout.has_source_margins()
        || doc.page_marks().first()?.family() != "fixed84"
        || classic_paragraph(doc, layout, WritingMode::Horizontal).is_some()
    {
        return None;
    }
    let view = crate::document_text_text_style::document_view_style_payload(doc, 0x1002)?;
    if view.len() != 32 || !view.starts_with(&[0, 0xb8]) || view[10] != 0x40 {
        return None;
    }
    let font = doc.default_font_size_mm100_candidate()?;
    if font == 0 {
        return None;
    }
    let marks = page_mark_normalized_record_headers(page);
    let rows: Vec<_> = LineMarkDeltas::new(line).intervals().collect();
    let runs = source_runs(doc, false)?;
    let mut grid = RowGrid::new();
    for (index, m) in marks.get(..expected)?.iter().enumerate() {
        let a = m.offset;
        let record = page.get(a..)?;
        let Some(pitch) = profile::checked_pitch(record, font) else {
            continue;
        };
        let Some(endpoint) = profile::Endpoint::read(record, font, pitch) else {
            continue;
        };
        let start = m.line_start as usize;
        let end = m.line_end as usize;
        if a != 12 + 84 * index
            || m.flags != 0x10000
            || end <= start
            || end - start >= layout.lines_per_page(WritingMode::Horizontal)
            || endpoint.first_font != font
            || pitch == 0
            || u32::try_from(end - start).ok()?.checked_mul(pitch)? != endpoint.last_top
            || hundredth_millimeters_to_css_px(endpoint.last_top.checked_add(u32::from(font))?)
                > layout.body_height_px()
        {
            continue;
        }
        let Some(intervals) = rows.get(start..=end) else {
            continue;
        };
        let mut found = Vec::new();
        let mut offsets = saved::sequential_offsets();
        if let Some(r) =
            runs.get(runs.partition_point(|r| r.2.unit_end() <= intervals[0].unit_start))
        {
            offsets(r.3, 0)?;
        }
        let mut valid = true;
        for (i, row) in intervals.iter().enumerate() {
            let Some((para, chars)) = super::source::source_char_range_by(
                row.unit_start..row.unit_end,
                &runs,
                &mut offsets,
            ) else {
                valid = false;
                break;
            };
            if let Some(p) = para {
                found.push((
                    p,
                    GridRow {
                        start: chars.start,
                        end: chars.end,
                        top: i as u32 * pitch,
                    },
                ));
            }
        }
        if valid {
            for (p, v) in found {
                grid.entry(p).or_default().push(v);
            }
        }
    }
    Some(grid)
}
