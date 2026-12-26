use std::fs;
use std::path::Path;

use crate::probe_format::{
    file_name, format_optional_i32, format_optional_isize, format_optional_u16,
    format_optional_usize, format_optional_usize_list, format_row_cell_offsets,
    format_uniform_delta,
};
use crate::probe_line_diff::line_diff_lines;
use crate::probe_page_diff::{page_diff_lines, page_tuples};
use crate::probe_signals::{JtdSignal, analyze_jtd};
use rjtd_core::layout_mark::line_mark::LineMarkInterval;

pub fn source_y_probe_compare_lines(
    base_path: &Path,
    candidate_path: &Path,
) -> Result<Vec<String>, String> {
    let base_bytes =
        fs::read(base_path).map_err(|error| format!("reading {}: {error}", base_path.display()))?;
    let candidate_bytes = fs::read(candidate_path)
        .map_err(|error| format!("reading {}: {error}", candidate_path.display()))?;

    let base_signal = analyze_jtd(&base_bytes);
    let candidate_signal = analyze_jtd(&candidate_bytes);
    let base_pages = page_tuples(&base_bytes);
    let candidate_pages = page_tuples(&candidate_bytes);

    let mut lines = Vec::new();
    lines.push(format!(
        "summary\tbase={}\tcandidate={}\tsourceSignatureSame={}",
        file_name(base_path),
        file_name(candidate_path),
        base_signal.source_signature_hash == candidate_signal.source_signature_hash
    ));
    lines.extend(line_diff_lines(&base_signal, &candidate_signal));
    lines.extend(page_diff_lines(
        &base_pages,
        &candidate_pages,
        &base_signal,
        &candidate_signal,
    ));
    lines.push(table_summary_line(&base_signal, &candidate_signal));
    if let Some(line) = table_line_header_summary_line(&base_signal, &candidate_signal) {
        lines.push(line);
    }
    append_table_flow_y_lines(&mut lines, &base_signal, &candidate_signal);
    lines.push("admission\tready=false\treason=direct-source-diff-diagnostic-only".to_string());
    Ok(lines)
}

fn table_summary_line(base: &JtdSignal, candidate: &JtdSignal) -> String {
    format!(
        "table-summary\tbaseCandidates={}\tcandidateCandidates={}\tbaseSparseCandidates={}\tcandidateSparseCandidates={}\tbaseNonEmptyCells={}\tcandidateNonEmptyCells={}\ttableSignatureSame={}",
        base.table_candidate_count,
        candidate.table_candidate_count,
        base.sparse_table_candidate_count,
        candidate.sparse_table_candidate_count,
        base.table_non_empty_cell_count,
        candidate.table_non_empty_cell_count,
        base.table_signature == candidate.table_signature
    )
}

fn table_line_header_summary_line(base: &JtdSignal, candidate: &JtdSignal) -> Option<String> {
    if base.table_line_header_rows.is_empty() && candidate.table_line_header_rows.is_empty() {
        return None;
    }

    let base_first = first_cell_offset(base);
    let candidate_first = first_cell_offset(candidate);
    let delta = base_first
        .zip(candidate_first)
        .map(|(base, candidate)| i32::from(candidate).saturating_sub(i32::from(base)));

    Some(format!(
        "table-line-header-summary\tbaseRows={}\tcandidateRows={}\tbaseFirstCellOffset={}\tcandidateFirstCellOffset={}\tfirstCellOffsetDelta={}\tbaseCellOffsets={}\tcandidateCellOffsets={}\tlineHeaderSignatureSame={}",
        base.table_line_header_rows.len(),
        candidate.table_line_header_rows.len(),
        format_optional_u16(base_first),
        format_optional_u16(candidate_first),
        format_optional_i32(delta),
        format_row_cell_offsets(&base.table_line_header_rows),
        format_row_cell_offsets(&candidate.table_line_header_rows),
        base.table_line_header_signature == candidate.table_line_header_signature
    ))
}

fn first_cell_offset(signal: &JtdSignal) -> Option<u16> {
    signal
        .table_line_header_rows
        .iter()
        .find_map(|row| row.cells.first().map(|cell| cell.offset_units))
}

struct RowAlignment {
    indexes: Vec<Option<usize>>,
    exact_count: usize,
}

impl RowAlignment {
    fn new(records: &[LineMarkInterval], rows: impl Iterator<Item = (usize, usize)>) -> Self {
        let mut exact_count = 0;
        let indexes = rows
            .map(|(start, end)| {
                if start >= end {
                    return None;
                }
                // Positive LineMark deltas produce sorted, adjacent half-open ranges.
                let index = records.partition_point(|record| record.unit_end <= start);
                let record = records.get(index)?;
                if start < record.unit_start || end > record.unit_end {
                    return None;
                }
                if start == record.unit_start && end == record.unit_end {
                    exact_count += 1;
                }
                Some(index)
            })
            .collect();
        Self {
            indexes,
            exact_count,
        }
    }

    fn for_signal(signal: &JtdSignal) -> Self {
        Self::new(
            &signal.line_records,
            signal
                .table_line_header_rows
                .iter()
                .map(|row| (row.source_units.start, row.source_units.end)),
        )
    }

    fn stride(&self) -> Option<isize> {
        let (_, rest) = self.indexes.split_first()?;
        uniform_record_delta(&self.indexes[..rest.len()], rest)
    }

    fn exact(&self) -> bool {
        !self.indexes.is_empty() && self.exact_count == self.indexes.len()
    }

    fn contiguous(&self) -> bool {
        self.exact() && (self.indexes.len() == 1 || self.stride() == Some(1))
    }

    fn blocker(&self, other: &Self) -> Option<&'static str> {
        if !self.exact() || !other.exact() {
            Some("line-mark-rows-not-exact-source-boundaries")
        } else if !self.contiguous() || !other.contiguous() {
            Some("line-mark-rows-not-contiguous")
        } else {
            None
        }
    }
}

fn append_table_flow_y_lines(lines: &mut Vec<String>, base: &JtdSignal, candidate: &JtdSignal) {
    if base.table_line_header_rows.is_empty() && candidate.table_line_header_rows.is_empty() {
        return;
    }
    let left = RowAlignment::for_signal(base);
    let right = RowAlignment::for_signal(candidate);
    let record_delta = uniform_record_delta(&left.indexes, &right.indexes);
    let first_source_start_delta = optional_usize_delta(
        first_row_source_start(base),
        first_row_source_start(candidate),
    );
    lines.push(format!(
        "table-flow-y-summary\tbaseRows={}\tcandidateRows={}\tbaseLineMarkRecords={}\tcandidateLineMarkRecords={}\tlineMarkRecordDelta={}\tuniformLineMarkRecordDelta={}\tbaseFirstRowSourceStart={}\tcandidateFirstRowSourceStart={}\tfirstRowSourceStartDelta={}",
        left.indexes.len(),right.indexes.len(),
        format_optional_usize_list(&left.indexes),
        format_optional_usize_list(&right.indexes),
        format_optional_isize(record_delta),
        format_uniform_delta(record_delta, &left.indexes, &right.indexes),
        format_optional_usize(first_row_source_start(base)),
        format_optional_usize(first_row_source_start(candidate)),
        format_optional_isize(first_source_start_delta)
    ));
    let blocker = left.blocker(&right);
    lines.push(format!(
        "table-flow-y-admission-summary\tbaseLineMarkRecordStride={}\tcandidateLineMarkRecordStride={}\tbaseExactSourceRangeMatchCount={}\tcandidateExactSourceRangeMatchCount={}\tbaseRowsExactAndContiguous={}\tcandidateRowsExactAndContiguous={}\tblocker={}",
        format_optional_isize(left.stride()),format_optional_isize(right.stride()),
        left.exact_count,right.exact_count,left.contiguous(),right.contiguous(),
        blocker.unwrap_or("-")
    ));
    if record_delta.is_some_and(|delta| delta != 0 && Some(delta) == first_source_start_delta) {
        let blocked_reason = blocker.unwrap_or("source-page-y-transform-not-proven");
        lines.push(format!(
            "table-flow-y-hypothesis\tstrideCorrelationObserved=true\ttransformProven=false\trenderAdmissible=false\thypothesis=line-mark-record-stride-correlates-with-flow-y\tblockedReason={blocked_reason}"
        ));
    }
}

fn uniform_record_delta(
    base_records: &[Option<usize>],
    candidate_records: &[Option<usize>],
) -> Option<isize> {
    if base_records.len() != candidate_records.len() || base_records.is_empty() {
        return None;
    }
    let mut deltas = base_records
        .iter()
        .zip(candidate_records)
        .map(|(base, candidate)| optional_usize_delta(*base, *candidate));
    let first_delta = deltas.next()??;
    if deltas.all(|delta| delta == Some(first_delta)) {
        Some(first_delta)
    } else {
        None
    }
}

fn first_row_source_start(signal: &JtdSignal) -> Option<usize> {
    signal
        .table_line_header_rows
        .first()
        .map(|row| row.source_units.start)
}

fn optional_usize_delta(base: Option<usize>, candidate: Option<usize>) -> Option<isize> {
    let base = isize::try_from(base?).ok()?;
    let candidate = isize::try_from(candidate?).ok()?;
    Some(candidate.saturating_sub(base))
}

#[test]
fn table_flow_distinguishes_gaps_from_inexact_boundaries() {
    let records = (0..3)
        .map(|i| LineMarkInterval {
            record_index: i,
            unit_start: 16 + i * 10,
            unit_end: 26 + i * 10,
            flag_word: 0,
        })
        .collect::<Vec<_>>();
    let align = |rows: &[(usize, usize)]| RowAlignment::new(&records, rows.iter().copied());
    let adjacent = align(&[(16, 26), (26, 36)]);
    let gap = align(&[(16, 26), (36, 46)]);
    assert_eq!(gap.exact_count, 2);
    assert_eq!(gap.stride(), Some(2));
    assert_eq!(
        gap.blocker(&adjacent),
        Some("line-mark-rows-not-contiguous")
    );
    assert_eq!(adjacent.blocker(&align(&[(16, 26)])), None);
    let inner = align(&[(17, 26), (26, 36)]);
    assert_eq!(inner.indexes, [Some(0), Some(1)]);
    assert_eq!(inner.exact_count, 1);
    assert_eq!(
        inner.blocker(&gap),
        Some("line-mark-rows-not-exact-source-boundaries")
    );
    assert!(!align(&[]).contiguous());
    assert_eq!(
        align(&[(0, 20), (20, 30), (20, 20), (46, 47)]).indexes,
        [None; 4]
    );
}
