//! Non-inline /DocumentText framing. The extent is authoritative for scanning,
//! independently of how much of the enclosed data is understood.

use super::{
    DocumentTextSourceSpan, RECORD_CLASS_PARAGRAPH_LINE, TEXT_RUN_MARKER, text_segment_range,
};

/// A complete non-inline frame in the text payload, in original stream coordinates.
/// No frame is returned for an invalid opener, length, boundary or footer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentTextRecord {
    start: usize,
    length: u16,
    class: u16,
    row_header: Option<RowHeaderValidation>,
}

/// Whether the observed item list fits inside a complete row header.
/// This says nothing about the meanings of the items or their geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowHeaderValidation {
    StructurallyValid,
    FramedButUnverified(RowHeaderIssue),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RowHeaderIssue {
    NonzeroPrefix,
    MissingTerminator,
    EarlyTerminator,
    TruncatedItemHeader,
    ItemCountOverrun,
}

impl RowHeaderIssue {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NonzeroPrefix => "nonzero-prefix",
            Self::MissingTerminator => "missing-terminator",
            Self::EarlyTerminator => "early-terminator",
            Self::TruncatedItemHeader => "truncated-item-header",
            Self::ItemCountOverrun => "item-count-overrun",
        }
    }
}

impl DocumentTextRecord {
    pub fn source_span(self) -> DocumentTextSourceSpan {
        DocumentTextSourceSpan::new(self.start, self.start + usize::from(self.length))
    }

    pub fn class(self) -> u16 {
        self.class
    }

    /// Only class 0x0010 records of at least 13 words have this profile.
    pub fn row_header_validation(self) -> Option<RowHeaderValidation> {
        self.row_header
    }

    /// Inspect a word-aligned opener in a stream. A named TextV.01 segment
    /// bounds both the opener and the complete footer.
    pub fn at(data: &[u8], start: usize) -> Option<Self> {
        let range = text_segment_range(data).unwrap_or(0..data.len() / 2);
        if !range.contains(&start) {
            return None;
        }
        Self::in_content(&data[..range.end * 2], start)
    }

    pub(super) fn in_content(data: &[u8], start: usize) -> Option<Self> {
        let tail = data.get(start.checked_mul(2)?..)?;
        let [0, 0x1c, hi, lo, len_hi, len_lo, ..] = tail else {
            return None;
        };
        let class = u16::from_be_bytes([*hi, *lo]);
        let length = u16::from_be_bytes([*len_hi, *len_lo]);
        // Inline class 1 brackets variable text with 001d/001e. Its opener
        // length does not delimit the whole record. Other classes use an
        // echoed trailer even when the inner profile is unknown or empty.
        if class == 1 || length < 7 {
            return None;
        }
        let bytes = tail.get(..usize::from(length) * 2)?;
        let words = bytes.as_chunks::<2>().0;
        let payload_end = words.len() - 4;
        if words[payload_end..]
            != [
                length.to_be_bytes(),
                [0, 0],
                class.to_be_bytes(),
                TEXT_RUN_MARKER.to_be_bytes(),
            ]
        {
            return None;
        }
        let row_header =
            (class == RECORD_CLASS_PARAGRAPH_LINE && length >= 13).then(
                || match validate_row_items(&words[3..payload_end]) {
                    Ok(()) => RowHeaderValidation::StructurallyValid,
                    Err(issue) => RowHeaderValidation::FramedButUnverified(issue),
                },
            );
        Some(Self {
            start,
            length,
            class,
            row_header,
        })
    }
}

// Item counts measure words, not bytes. Only interpret a tag at an item
// boundary; marker values (including ffff) are legal inside an opaque value.
fn validate_row_items(payload: &[[u8; 2]]) -> Result<(), RowHeaderIssue> {
    let Some(payload) = payload.strip_prefix(&[[0, 0]]) else {
        return Err(RowHeaderIssue::NonzeroPrefix);
    };
    let Some(mut items) = payload.strip_suffix(&[[0xff, 0xff], [0, 0]]) else {
        return Err(RowHeaderIssue::MissingTerminator);
    };
    while !items.is_empty() {
        let [tag, count, rest @ ..] = items else {
            return Err(RowHeaderIssue::TruncatedItemHeader);
        };
        if *tag == [0xff, 0xff] {
            return Err(RowHeaderIssue::EarlyTerminator);
        }
        items = rest
            .get(usize::from(u16::from_be_bytes(*count))..)
            .ok_or(RowHeaderIssue::ItemCountOverrun)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document_text::{
        extract_document_text, map_document_text, map_document_text_content,
        parse_document_text_row_headers, units_to_be_bytes,
    };

    fn frame(class: u16, payload: &[u16]) -> Vec<u16> {
        let length = (payload.len() + 7) as u16;
        let mut words = vec![0x1c, class, length];
        words.extend(payload);
        words.extend([length, 0, class, 0x1f]);
        words
    }

    #[test]
    fn distinguishes_item_structure_from_framing_without_reading_values_as_tags() {
        use RowHeaderIssue::*;
        let mut words = vec![0x1f, 65];
        let headers: &[(&[u16], Option<RowHeaderIssue>)] = &[
            (&[0, 0x8f, 3, 0x1d, 0xffff, 0x1f, 0xffff, 0], None),
            (&[0, 0x20, 2, 3, 4, 0xf001, 0, 0xffff, 0], None),
            (&[0, 0x8f, 0xffff, 1, 0xffff, 0], Some(ItemCountOverrun)),
            (&[0, 0x8f, 0, 1, 0xffff, 0], Some(TruncatedItemHeader)),
            (&[0, 0x8f, 1, 0x1f, 0, 0], Some(MissingTerminator)),
            (&[0, 0x8f, 1, 0x1d, 0xffff, 1], Some(MissingTerminator)),
            (&[0, 0x8f, 0, 0xffff, 0, 0xffff, 0], Some(EarlyTerminator)),
            (&[1, 0x8f, 1, 0, 0xffff, 0], Some(NonzeroPrefix)),
        ];
        for (payload, _) in headers {
            words.extend(frame(0x10, payload));
        }
        words.push(66);
        let data = units_to_be_bytes(&words);
        assert_eq!(extract_document_text(&data), "AB");
        let map = map_document_text(&data);
        assert_eq!(map.records().len(), headers.len());
        let mut index = 2;
        for (record, &(payload, issue)) in map.records().iter().zip(headers) {
            let expected = issue.map_or(
                RowHeaderValidation::StructurallyValid,
                RowHeaderValidation::FramedButUnverified,
            );
            assert_eq!(record.row_header_validation(), Some(expected));
            assert_eq!(DocumentTextRecord::at(&data, index), Some(*record));
            index += payload.len() + 7;
            assert_eq!(record.source_span().unit_end(), index);
        }
        let inventory = parse_document_text_row_headers(&data);
        assert_eq!(inventory.len(), headers.len() - 1);
        assert_eq!(
            inventory[1].validation(),
            RowHeaderValidation::FramedButUnverified(ItemCountOverrun)
        );
    }

    #[test]
    fn refuses_every_truncation_and_each_nonmatching_footer_word() {
        let header = frame(0x10, &[0, 0x8f, 3, 10, 0, 0, 0xffff, 0]);
        let data = units_to_be_bytes(&header);
        for end in 0..data.len() {
            assert!(map_document_text(&data[..end]).records().is_empty());
        }
        for i in header.len() - 4..header.len() {
            let mut bad = header.clone();
            bad[i] ^= 1;
            assert!(
                map_document_text(&units_to_be_bytes(&bad))
                    .records()
                    .is_empty()
            );
        }
    }

    #[test]
    fn a_second_item_is_never_admitted_as_a_run_pair() {
        // The extra tag and its count look like a run that fills a two-unit grid.
        let mut words = frame(0x10, &[0, 0x8f, 3, 2, 0, 0, 0x23, 0, 0xffff, 0]);
        words.extend(frame(0x10, &[0, 0x8f, 5, 2, 0, 0, 0x23, 0, 0xffff, 0]));
        let data = units_to_be_bytes(&words);
        let (map, rows) = crate::document_text::map_document_text_with_row_headers(&data);
        assert_eq!(map, map_document_text(&data));
        assert_eq!(rows, parse_document_text_row_headers(&data));
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter().all(|r| r.geometry_complete()
                && r.validation() == RowHeaderValidation::StructurallyValid)
        );
        assert!(!rows[0].has_single_run_item());
        assert!(rows[1].has_single_run_item());
    }

    #[test]
    fn respects_declared_text_end_even_when_a_footer_or_another_header_follows() {
        let record = frame(0x10, &[0, 0x8f, 1, 12, 0xffff, 0]);
        let mut data = b"SsmgV.01".to_vec();
        data.resize(20, 0);
        data.extend(b"TextV.01");
        data.extend((record.len() as u32 - 1).to_be_bytes());
        data.extend(units_to_be_bytes(&record));
        data.extend(units_to_be_bytes(&record));
        data.push(0);
        assert!(map_document_text(&data).records().is_empty());
        assert!(parse_document_text_row_headers(&data).is_empty());
        for start in [0, 16, 16 + record.len(), usize::MAX] {
            assert_eq!(DocumentTextRecord::at(&data, start), None);
        }
        // A standalone sheet payload has its own bounds and starts at word zero.
        let content = map_document_text_content(&data[32..]);
        assert_eq!(content.records().len(), 2);
        assert_eq!(
            content.records()[1].source_span().unit_end(),
            2 * record.len()
        );
    }

    #[test]
    fn skips_markers_in_other_framed_fields_without_consuming_the_following_inline() {
        for (class, payload) in [
            (0, &[0, 0x30, 0xffff, 0x507, 0x12, 0x1d, 0][..]),
            (0x20, &[0, 0x10, 0x1f, 65, 0]),
            (0x30, &[0, 0x1d, 80, 0xff, 0]),
        ] {
            let mut words = vec![0x1f];
            words.extend(frame(class, payload));
            words.extend([0x1c, 1, 7, 0, 0, 1, 0x1d, 66, 0x1e, 5, 0, 1, 0x1f, 67]);
            let data = units_to_be_bytes(&words);
            assert_eq!(extract_document_text(&data), "BC");
            let map = map_document_text(&data);
            assert_eq!(map.records().len(), 1);
            assert_eq!(map.records()[0].class(), class);
            assert_eq!(map.records()[0].row_header_validation(), None);
            assert_eq!(
                map.entries().iter().map(|e| e.text()).collect::<String>(),
                "BC"
            );
        }
    }

    #[test]
    fn retains_empty_and_unclassified_frames_without_assigning_a_row_profile() {
        let mut words = frame(0x10, &[0, 0xffff, 0]);
        words.extend(frame(0x7777, &[0, 0x1f, 65]));
        words.push(66);
        let data = units_to_be_bytes(&words);
        let map = map_document_text(&data);
        assert_eq!(map.records().len(), 2);
        assert!(
            map.records()
                .iter()
                .all(|r| r.row_header_validation().is_none())
        );
        assert_eq!(extract_document_text(&data), "B");
        let inline = units_to_be_bytes(&frame(1, &[0, 0, 1, 0x1d, 65, 0x1e]));
        assert_eq!(DocumentTextRecord::at(&inline, 0), None);
    }

    #[test]
    fn never_uses_stream_header_words_as_an_inline_context() {
        let mut bytes = b"SsmgV.01".to_vec();
        bytes.resize(20, 0);
        bytes.extend(b"TextV.01");
        bytes.extend(3u32.to_be_bytes());
        bytes.extend(units_to_be_bytes(&[0x1d, 65, 0x1e]));
        let map = map_document_text(&bytes);
        assert_eq!(map.entries()[0].selector(), None);
    }
}
