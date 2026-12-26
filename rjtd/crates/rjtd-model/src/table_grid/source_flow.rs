#[cfg(feature = "rendering")]
pub(crate) fn native_rule_text_supported(text: &str) -> bool {
    text.chars().all(native_rule_character_supported)
}

#[cfg(feature = "rendering")]
pub(crate) fn native_rule_character_supported(character: char) -> bool {
    character.is_ascii_graphic()
        || character == ' '
        || matches!(character, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff01}'..='\u{ffef}')
}

#[cfg(feature = "rendering")]
use crate::*;

#[cfg(feature = "rendering")]
#[derive(Debug, Clone, Copy)]
pub(crate) struct NativeControlTableRowHeader {
    pub(crate) start_unit: usize,
    pub(crate) grid_extent: u16,
    pub(crate) left_edge_units: u16,
}

#[cfg(feature = "rendering")]
#[derive(Debug)]
pub(crate) struct NativeControlFlowSourceLine {
    pub(crate) text: String,
    pub(crate) source_span: TextSourceSpan,
    pub(crate) leading_ascii_space_count: usize,
    pub(crate) line_mark_record_index: usize,
}

#[cfg(feature = "rendering")]
pub(crate) fn native_flow_source_lines(
    entry: &DocumentTextFlowEvent,
) -> Option<Vec<NativeControlFlowSourceLine>> {
    if entry.text().contains('\r') || !entry.text().is_ascii() {
        return None;
    }
    let mut offset_units = entry.unit_start();
    let mut lines = Vec::new();
    for chunk in entry.text().split_inclusive('\n') {
        let text = chunk.strip_suffix('\n').unwrap_or(chunk);
        let chunk_units = chunk.encode_utf16().count();
        let text_units = text.encode_utf16().count();
        if !text.is_empty() {
            if !text
                .chars()
                .all(|character| character.is_ascii_graphic() || character == ' ')
            {
                return None;
            }
            let leading_ascii_space_count = text
                .chars()
                .take_while(|character| *character == ' ')
                .count();
            if leading_ascii_space_count == text.chars().count() {
                return None;
            }
            lines.push(NativeControlFlowSourceLine {
                text: text.to_string(),
                source_span: TextSourceSpan::new(
                    offset_units * 2,
                    (offset_units + text_units) * 2,
                    offset_units,
                    offset_units + text_units,
                ),
                leading_ascii_space_count,
                line_mark_record_index: 0,
            });
        }
        offset_units = offset_units.checked_add(chunk_units)?;
    }
    (offset_units == entry.unit_end()).then_some(lines)
}

#[cfg(feature = "rendering")]
pub(crate) fn native_control_table_trailing_empty_row_record(
    flow: &DocumentTextFlow,
    start_unit: usize,
    grid_extent: u16,
    left_edge_units: u16,
    rows: &[DocumentTextControlTableRow],
    intervals: &[ShanaiLanLineMarkInterval],
) -> Option<usize> {
    let start = rows.iter().position(|row| row.source_start == start_unit)?;
    let mut final_record = None;
    let mut next_unit = start_unit;
    for row in rows.iter().skip(start).take(64) {
        if row.source_start != next_unit || row.cells.iter().any(|cell| !cell.text.is_empty()) {
            break;
        }
        let Some(parent) = native_parent_row_header(flow, row.source_start) else {
            break;
        };
        if parent.start_unit != row.source_start
            || parent.grid_extent != grid_extent
            || parent.left_edge_units != left_edge_units
        {
            break;
        }
        let Some(interval) = intervals.iter().find(|interval| {
            interval.unit_start == row.source_start && interval.unit_end == row.source_end
        }) else {
            break;
        };
        final_record = Some(interval.record_index);
        next_unit = row.source_end;
    }
    final_record
}

#[cfg(feature = "rendering")]
pub(crate) fn native_matched_cell_headers<'a>(
    row: &'a TableCandidateLineHeaderRow,
    interval: &TableCandidateInterval,
) -> Option<Vec<&'a ShanaiLanLineHeader>> {
    let mut headers: Vec<&ShanaiLanLineHeader> = Vec::new();
    for segment in interval.column_segments() {
        let start = segment.source_start()?;
        let header = row
            .headers
            .iter()
            .filter(|header| header.end / 2 == start)
            .collect::<Vec<_>>();
        if header.len() != 1
            || headers
                .iter()
                .any(|existing| existing.start == header[0].start)
        {
            return None;
        }
        headers.push(header[0]);
    }
    Some(headers)
}

#[cfg(feature = "rendering")]
pub(crate) fn native_parent_row_header(
    flow: &DocumentTextFlow,
    row_start_unit: usize,
) -> Option<NativeControlTableRowHeader> {
    // A parent can start the row or end immediately before it. A word pattern
    // nested inside another record cannot be a parent. Keep ambiguous rows out.
    let mut candidates = [
        flow.event_ending_at(row_start_unit),
        flow.record_at(row_start_unit),
    ]
    .into_iter()
    .flatten()
    .filter_map(|event| {
        let values = event.table_row_header_fields(0)?;
        Some(NativeControlTableRowHeader {
            start_unit: event.unit_start(),
            grid_extent: values[0],
            left_edge_units: values[2],
        })
    });
    let parent = candidates.next()?;
    candidates.next().is_none().then_some(parent)
}
