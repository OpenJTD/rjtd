use crate::probe_signals::JtdSignal;
use rjtd_core::layout_mark::line_mark::LineMarkInterval;

pub(crate) fn line_diff_lines(base: &JtdSignal, candidate: &JtdSignal) -> Vec<String> {
    let mut lines = vec![format!(
        "line-summary\tbaseDeclared={}\tcandidateDeclared={}\tbaseParsed={}\tcandidateParsed={}\tlineSignatureSame={}",
        base.line_declared_count,
        candidate.line_declared_count,
        base.line_parsed_records,
        candidate.line_parsed_records,
        base.line_signature == candidate.line_signature
    )];
    for record_index in 0..base.line_records.len().max(candidate.line_records.len()) {
        match (
            base.line_records.get(record_index),
            candidate.line_records.get(record_index),
        ) {
            (Some(left), Some(right)) if left == right => {}
            (Some(left), Some(right)) => lines.push(line_record_diff(
                record_index,
                "changed",
                Some(left),
                Some(right),
            )),
            (Some(left), None) => {
                lines.push(line_record_diff(record_index, "removed", Some(left), None));
            }
            (None, Some(right)) => {
                lines.push(line_record_diff(record_index, "added", None, Some(right)));
            }
            (None, None) => {}
        }
    }
    if lines.len() == 1 {
        lines.push("line-delta-diff\tstatus=none".to_string());
    }
    lines
}

fn line_record_diff(
    record_index: usize,
    status: &str,
    base: Option<&LineMarkInterval>,
    candidate: Option<&LineMarkInterval>,
) -> String {
    format!(
        "line-delta-diff\trecord={record_index}\tstatus={status}\tbaseDelta={}\tcandidateDelta={}\tbaseFlag={}\tcandidateFlag={}\tbaseSpan={}\tcandidateSpan={}",
        base.map_or("-".to_string(), |record| record.delta().to_string()),
        candidate.map_or("-".to_string(), |record| record.delta().to_string()),
        base.map_or("-".to_string(), |record| format!(
            "0x{:04x}",
            record.flag_word
        )),
        candidate.map_or("-".to_string(), |record| format!(
            "0x{:04x}",
            record.flag_word
        )),
        base.map_or("-".to_string(), span),
        candidate.map_or("-".to_string(), span)
    )
}

fn span(record: &LineMarkInterval) -> String {
    format!("{}-{}", record.unit_start, record.unit_end)
}
