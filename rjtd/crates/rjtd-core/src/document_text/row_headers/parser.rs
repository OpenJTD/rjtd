use super::super::{
    DocumentTextMap, DocumentTextRecord, map_document_text, scanner, text_segment_range,
};
use super::types::*;

pub fn parse_document_text_row_headers(data: &[u8]) -> Vec<DocumentTextRowHeaderRecord> {
    let mut records = Vec::new();
    scanner::scan(
        data,
        text_segment_range(data),
        |_, _| {},
        |frame| {
            if let Some(record) = row_header(data, frame) {
                records.push(record);
            }
        },
    );
    records.sort_unstable_by_key(|row| row.source_span().unit_start());
    records
}

/// Build both diagnostics from one scan, using only top-level row frames.
pub fn map_document_text_with_row_headers(
    data: &[u8],
) -> (DocumentTextMap, Vec<DocumentTextRowHeaderRecord>) {
    let map = map_document_text(data);
    let rows = map
        .records()
        .iter()
        .filter_map(|&frame| row_header(data, frame))
        .collect();
    (map, rows)
}

fn row_header(data: &[u8], frame: DocumentTextRecord) -> Option<DocumentTextRowHeaderRecord> {
    let validation = frame.row_header_validation()?;
    let span = frame.source_span();
    let words = data[span.byte_start()..span.byte_end()].as_chunks::<2>().0;
    // The existing state/run inventory covers only the 008f-first profile.
    if u16::from_be_bytes(words[4]) != 0x008f {
        return None;
    }
    let fixed_fields = DocumentTextRowHeaderFixedFields::new(std::array::from_fn(|i| {
        u16::from_be_bytes(words[3 + i])
    }));
    let raw_payload_words = words[9..words.len() - 4]
        .iter()
        .copied()
        .map(u16::from_be_bytes)
        .collect::<Vec<_>>();
    let (mut pairs, raw_tail_words, tail_truncated) = parse_document_text_row_header_pairs(
        &raw_payload_words,
        span.unit_start() + 9,
        fixed_fields.w8(),
    );
    let geometry_complete = row_header_geometry_complete(
        &pairs,
        &raw_tail_words,
        tail_truncated,
        fixed_fields.w8(),
        fixed_fields.grid_extent(),
    );
    for pair in &mut pairs {
        pair.geometry_complete = geometry_complete;
    }
    Some(DocumentTextRowHeaderRecord {
        validation,
        source_span: span,
        total_len_words: words.len() as u16,
        fixed_fields,
        raw_payload_words,
        pairs,
        raw_tail_words,
        tail_truncated,
        geometry_complete,
    })
}

fn parse_document_text_row_header_pairs(
    payload_words: &[u16],
    payload_unit_start: usize,
    cursor_start: u16,
) -> (Vec<DocumentTextRowHeaderPair>, Vec<u16>, bool) {
    let mut pairs = Vec::new();
    let mut index = 0usize;
    let mut cursor = u32::from(cursor_start);

    while index + 1 < payload_words.len() {
        if payload_words[index] == 0xffff && payload_words[index + 1] == 0x0000 {
            break;
        }
        let state_code = payload_words[index];
        let run_length = payload_words[index + 1];
        let start_unit = cursor + 1;
        let end_unit = cursor + u32::from(run_length) + 1;
        pairs.push(DocumentTextRowHeaderPair::new(
            payload_unit_start + index,
            state_code,
            run_length,
            start_unit,
            end_unit,
            DocumentTextRowHeaderPairClassification::from_pair(state_code, run_length),
        ));
        cursor = end_unit;
        index += 2;
    }

    let raw_tail_words = payload_words[index..].to_vec();
    let tail_truncated = !raw_tail_words.len().is_multiple_of(2);
    (pairs, raw_tail_words, tail_truncated)
}

fn row_header_geometry_complete(
    pairs: &[DocumentTextRowHeaderPair],
    raw_tail_words: &[u16],
    tail_truncated: bool,
    cursor_start: u16,
    grid_extent: u16,
) -> bool {
    if tail_truncated {
        return false;
    }
    if !(raw_tail_words.is_empty() || raw_tail_words == [0xffff, 0x0000]) {
        return false;
    }

    let pair_consumed_units = pairs
        .iter()
        .map(|pair| u32::from(pair.run_length()) + 1)
        .sum::<u32>();
    u32::from(grid_extent) == u32::from(cursor_start) + pair_consumed_units + 1
}
