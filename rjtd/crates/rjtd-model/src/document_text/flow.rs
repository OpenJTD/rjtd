use crate::{
    DocumentTatechuyokoCandidate, DocumentTextElement, DocumentTextMap, DocumentTextMapKind,
    DocumentTextPayload, TextCountRangeOverlapBasis, TextSourceSpan, native_tatechuyoko_candidates,
};
use std::borrow::Cow;

pub use rjtd_core::document_text::{RowHeaderIssue, RowHeaderValidation};

/// Read visible source text without the paragraph model's extra line endings.
/// Only a verified pair of vertical writing caches can supply otherwise
/// skipped digits. Keep the underlying token map available for diagnostics.
pub fn document_text_with_source_breaks(payload: &DocumentTextPayload) -> Cow<'_, str> {
    if !payload.elements_with_source().any(|(element, entry)| {
        entry.is_some()
            && matches!(element, DocumentTextElement::SkippedInlineText(s)
                if s.selector() == Some(0x101))
    }) {
        return Cow::Borrowed(payload.text());
    }
    let candidates = native_tatechuyoko_candidates(&DocumentTextFlow::from_map(
        payload.source_name(),
        payload.bytes(),
        payload.text_map(),
    ));
    if candidates.is_empty() {
        return Cow::Borrowed(payload.text());
    }
    let mut text = String::with_capacity(payload.text().len());
    for (element, entry) in payload.elements_with_source() {
        match element {
            DocumentTextElement::TextRun(run) => text.push_str(run),
            DocumentTextElement::InlineText(segment) => text.push_str(segment.text()),
            DocumentTextElement::SkippedInlineText(_) => {
                if let Some(number) = entry
                    .and_then(|e| DocumentTatechuyokoCandidate::for_skipped_inline(&candidates, e))
                {
                    text.push_str(number.text());
                }
            }
            DocumentTextElement::ControlBoundary(_) => {}
        }
    }
    Cow::Owned(text)
}

/// Original payload order and framing, independent of row/cell projections and
/// edits to the fallback paragraph model. Record fields remain undecoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentTextFlow {
    source: String,
    source_span: TextSourceSpan,
    events: Vec<DocumentTextFlowEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentTextFlowKind {
    Text,
    Inline,
    SkippedInline,
    Control,
    Record,
    Opaque,
}

impl DocumentTextFlowKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Inline => "inline",
            Self::SkippedInline => "skipped-inline",
            Self::Control => "control",
            Self::Record => "record",
            Self::Opaque => "opaque",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentTextFlowEvent {
    kind: DocumentTextFlowKind,
    source_span: TextSourceSpan,
    selector: Option<u16>,
    code: Option<u16>,
    text: String,
    raw_words: Vec<u16>,
    row_header_validation: Option<RowHeaderValidation>,
}

impl DocumentTextFlow {
    pub(crate) fn from_map(source: &str, bytes: &[u8], map: &DocumentTextMap) -> Self {
        let (start, end) = map.content_span().map_or((0, bytes.len() / 2), |span| {
            (span.unit_start(), span.unit_end())
        });
        let mut events = Vec::new();
        let mut cursor = start;
        // Records and mapped text are both in source order. The single-word
        // control at a record opener is already covered by the complete frame.
        // Leading records can exist even when the map has no such control.
        let mut entries = map.entries().iter().peekable();
        for record in map.records() {
            let span = record.source_span();
            while let Some(entry) = entries.next_if(|entry| entry.unit_start() < span.unit_start())
            {
                Self::push_entry(&mut events, bytes, &mut cursor, entry);
            }
            let opener = entries.next_if(|entry| entry.unit_start() == span.unit_start());
            debug_assert!(opener.is_none_or(|entry| entry.code() == Some(0x001c)));
            Self::push_opaque(&mut events, bytes, cursor, span.unit_start());
            events.push(DocumentTextFlowEvent {
                kind: DocumentTextFlowKind::Record,
                source_span: unit_span(span.unit_start(), span.unit_end()),
                selector: None,
                // Only a mapped opener is a control boundary for table projections.
                code: opener.and_then(crate::DocumentTextMapEntry::code),
                text: String::new(),
                raw_words: words(bytes, span.unit_start(), span.unit_end()),
                row_header_validation: record.row_header_validation(),
            });
            cursor = span.unit_end();
        }
        for entry in entries {
            Self::push_entry(&mut events, bytes, &mut cursor, entry);
        }
        Self::push_opaque(&mut events, bytes, cursor, end);
        Self {
            source: source.to_string(),
            source_span: unit_span(start, end),
            events,
        }
    }

    fn push_entry(
        events: &mut Vec<DocumentTextFlowEvent>,
        bytes: &[u8],
        cursor: &mut usize,
        entry: &crate::DocumentTextMapEntry,
    ) {
        debug_assert!(entry.unit_start() >= *cursor);
        Self::push_opaque(events, bytes, *cursor, entry.unit_start());
        let kind = match entry.kind() {
            DocumentTextMapKind::TextRun => DocumentTextFlowKind::Text,
            DocumentTextMapKind::InlineText => DocumentTextFlowKind::Inline,
            DocumentTextMapKind::SkippedInlineText => DocumentTextFlowKind::SkippedInline,
            DocumentTextMapKind::ControlBoundary => DocumentTextFlowKind::Control,
        };
        events.push(DocumentTextFlowEvent {
            kind,
            source_span: TextSourceSpan::from_document_text_entry(entry),
            selector: entry.selector(),
            code: entry.code(),
            text: entry.text().to_string(),
            raw_words: if kind == DocumentTextFlowKind::Control {
                words(bytes, entry.unit_start(), entry.unit_end())
            } else {
                Vec::new()
            },
            row_header_validation: None,
        });
        *cursor = entry.unit_end();
    }

    fn push_opaque(
        events: &mut Vec<DocumentTextFlowEvent>,
        bytes: &[u8],
        start: usize,
        end: usize,
    ) {
        if start < end {
            events.push(DocumentTextFlowEvent {
                kind: DocumentTextFlowKind::Opaque,
                source_span: unit_span(start, end),
                selector: None,
                code: None,
                text: String::new(),
                raw_words: words(bytes, start, end),
                row_header_validation: None,
            });
        }
    }

    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn source_span(&self) -> &TextSourceSpan {
        &self.source_span
    }
    pub fn events(&self) -> &[DocumentTextFlowEvent] {
        &self.events
    }

    pub(crate) fn events_overlapping(
        &self,
        range: std::ops::Range<usize>,
    ) -> impl Iterator<Item = &DocumentTextFlowEvent> {
        let first = self
            .events
            .partition_point(|event| event.unit_end() <= range.start);
        self.events[first..]
            .iter()
            .take_while(move |event| !range.is_empty() && event.unit_start() < range.end)
    }

    pub(crate) fn text_for_range(
        &self,
        start: usize,
        end: usize,
        basis: TextCountRangeOverlapBasis,
    ) -> String {
        let Some(range) = basis.unit_range(start, end) else {
            return String::new();
        };
        self.events_overlapping(range.clone())
            .filter(|event| {
                matches!(
                    event.kind(),
                    DocumentTextFlowKind::Text | DocumentTextFlowKind::Inline
                )
            })
            .map(|event| {
                super::source_spans::visible_text_overlap(
                    event.text(),
                    event.unit_start()..event.unit_end(),
                    event.kind() == DocumentTextFlowKind::Inline,
                    range.clone(),
                )
            })
            .collect()
    }

    pub(crate) fn event_ending_at(&self, end: usize) -> Option<&DocumentTextFlowEvent> {
        let index = self
            .events
            .binary_search_by_key(&end, DocumentTextFlowEvent::unit_end)
            .ok()?;
        self.events.get(index)
    }

    pub(crate) fn record_at(&self, start: usize) -> Option<&DocumentTextFlowEvent> {
        let index = self
            .events
            .binary_search_by_key(&start, DocumentTextFlowEvent::unit_start)
            .ok()?;
        let event = &self.events[index];
        (event.kind == DocumentTextFlowKind::Record).then_some(event)
    }
}

impl DocumentTextFlowEvent {
    pub fn kind(&self) -> DocumentTextFlowKind {
        self.kind
    }
    pub fn source_span(&self) -> &TextSourceSpan {
        &self.source_span
    }
    pub fn unit_start(&self) -> usize {
        self.source_span.unit_start()
    }
    pub fn unit_end(&self) -> usize {
        self.source_span.unit_end()
    }
    pub fn selector(&self) -> Option<u16> {
        self.selector
    }
    pub fn code(&self) -> Option<u16> {
        self.code
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    /// A grouping or annotation frame fragment surrounding inline ruby text.
    /// Classification of the paired runs remains with the document model.
    pub fn is_reading_frame(&self) -> bool {
        match self.kind() {
            DocumentTextFlowKind::Opaque => matches!(
                self.raw_words(),
                [1, 7, 0, 0, 3] | [1, 7, 0, 1, 0x82 | 0x882] | [5, 0, 1, 31]
            ),
            DocumentTextFlowKind::Control => self.code() == Some(28),
            DocumentTextFlowKind::Record => {
                self.raw_words() == [28, 0, 12, 0, 5, 0, 517, 512, 12, 0, 0, 31]
            }
            DocumentTextFlowKind::SkippedInline => matches!(self.selector(), Some(0x82 | 0x882)),
            _ => false,
        }
    }
    pub fn raw_words(&self) -> &[u16] {
        &self.raw_words
    }
    /// Structural evidence only. An unverified frame retains all its original words.
    pub fn row_header_validation(&self) -> Option<RowHeaderValidation> {
        self.row_header_validation
    }

    /// Record framing is sufficient to preserve raw data. Layout candidates
    /// that read item values also require an intact item list.
    pub(crate) fn verified_row_words(&self) -> Option<&[u16]> {
        (self.row_header_validation == Some(RowHeaderValidation::StructurallyValid))
            .then_some(self.raw_words())
    }

    /// A bare row header or explicit paragraph spacing can separate literal
    /// breaks. Line pitch and alignment alone also occur on structural rows.
    pub(crate) fn preserves_paragraph_breaks(&self) -> bool {
        if self.empty_row_header() {
            return true;
        }
        let Some(words) = self.verified_row_words() else {
            return false;
        };
        if let Some(format) = crate::JtdParagraphFormat::from_record(words) {
            return format.after != crate::JtdAfterSpace::Inherit;
        }
        // A nonzero before-distance is outside the writer's supported
        // profile. Recognize the spacing items without rewriting them.
        let [0x22, 2, 0x8000, 1..=5000, rest @ ..] = &words[4..words.len() - 6] else {
            return false;
        };
        match rest {
            [] => true,
            [0x23, 2, 0x8000, 0..=5000, tail @ ..] => {
                matches!(tail, [] | [0x26, 5, 1, 0, 0, 0, 0])
            }
            _ => false,
        }
    }

    /// The minimum framed paragraph has a terminator but no item list.
    /// It can occupy a line without supplying a verified property.
    pub(crate) fn empty_row_header(&self) -> bool {
        self.record_class() == Some(16)
            && self.raw_words() == [28, 16, 10, 0, 65535, 0, 10, 0, 16, 31]
    }

    /// The 008f profile has three fixed value words before any run pairs.
    pub(crate) fn table_row_header_fields(&self, prefix_words: usize) -> Option<&[u16]> {
        let words = self.verified_row_words()?;
        let [0x008f, count, values @ ..] = words.get(4 + prefix_words..words.len() - 6)? else {
            return None;
        };
        // Do not interpret another item as an extension of the geometry.
        (values.len() >= 3 && values.len() == usize::from(*count)).then_some(values)
    }

    pub fn record_class(&self) -> Option<u16> {
        (self.kind == DocumentTextFlowKind::Record).then(|| self.raw_words[1])
    }
}

fn unit_span(start: usize, end: usize) -> TextSourceSpan {
    TextSourceSpan::new(start * 2, end * 2, start, end)
}

fn words(bytes: &[u8], start: usize, end: usize) -> Vec<u16> {
    bytes[start * 2..end * 2]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|word| u16::from_be_bytes(*word))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table_candidates_from_document_text_controls;
    use rjtd_core::document_text::map_document_text;

    fn named_stream(body: &[u16], tail: &[u16]) -> Vec<u8> {
        let mut bytes = b"SsmgV.01".to_vec();
        bytes.extend_from_slice(&[0; 12]);
        bytes.extend_from_slice(b"TextV.01");
        bytes.extend_from_slice(&(body.len() as u32).to_be_bytes());
        bytes.extend(body.iter().chain(tail).flat_map(|word| word.to_be_bytes()));
        bytes
    }

    #[test]
    #[cfg(feature = "rendering")]
    fn nested_cell_frames_and_partial_ranges_cannot_supply_table_headers() {
        let cell = [0x1c, 0x30, 12, 0, 2, 9, 0xff, 0, 12, 0, 0x30, 0x1f];
        let mut body = vec![0x1c, 0x10, 24, 0, 0x7777, 12];
        body.extend(cell);
        body.extend([0xffff, 0, 24, 0, 0x10, 0x1f]);
        body.extend(cell);
        let bytes = named_stream(&body, &[]);
        let flow = DocumentTextFlow::from_map("/DocumentText", &bytes, &map_document_text(&bytes));
        assert_eq!(flow.cell_line_headers(16..52).count(), 1);
        assert_eq!(flow.cell_line_headers(16..40).count(), 0);
        assert_eq!(flow.cell_line_headers(41..52).count(), 0);
        assert_eq!(flow.cell_line_headers(40..51).count(), 0);
        assert_eq!(flow.cell_line_headers(40..52).next().unwrap().start, 80);
    }

    #[test]
    fn unverified_and_multi_item_rows_keep_words_without_becoming_table_parents() {
        for (count, expected) in [
            (3, RowHeaderValidation::StructurallyValid),
            (
                6,
                RowHeaderValidation::FramedButUnverified(RowHeaderIssue::ItemCountOverrun),
            ),
        ] {
            let body = [
                0x1c, 0x10, 17, 0, 0x8f, count, 2, 0, 0, 0x23, 0, 0xffff, 0, 17, 0, 0x10, 0x1f,
            ];
            let bytes = named_stream(&body, &[]);
            let flow =
                DocumentTextFlow::from_map("/DocumentText", &bytes, &map_document_text(&bytes));
            let event = flow.record_at(16).unwrap();
            assert_eq!(event.raw_words(), body);
            assert_eq!(event.row_header_validation(), Some(expected));
            assert_eq!(event.table_row_header_fields(0), None);
            assert_eq!(event.rule_parent_offset_candidate(), None);
        }
    }

    #[test]
    fn visible_ranges_exclude_inline_markers_and_annotations_in_both_coordinate_systems() {
        use TextCountRangeOverlapBasis::{Byte, Unit};
        let mut body = vec![0x1c, 1, 7, 0, 0, 1, 0x1d];
        body.extend("A𠮷B".encode_utf16());
        body.extend([
            0x1e, 5, 0, 1, 0x1f, 0x1c, 1, 7, 0, 1, 0x88, 0x1d, 88, 0x1e, 5, 0, 1, 0x1f, 67,
        ]);
        let bytes = named_stream(&body, &[]);
        let map = map_document_text(&bytes);
        let flow = DocumentTextFlow::from_map("/DocumentText", &bytes, &map);
        assert!(
            flow.events()
                .iter()
                .any(|e| e.kind() == DocumentTextFlowKind::SkippedInline && e.text() == "X")
        );
        for (start, end, basis, visible) in [
            (16, 16 + body.len(), Unit, "A𠮷BC"),
            (22, 23, Unit, ""),
            (23, 24, Unit, "A"),
            (24, 26, Unit, "𠮷"),
            (26, 27, Unit, "B"),
            (27, 28, Unit, ""),
            (46, 48, Byte, "A"),
            (49, 51, Byte, "𠮷"),
            (49, 49, Byte, ""),
            (25, 25, Unit, ""),
            (30, 23, Unit, ""),
            (54, 56, Byte, ""),
        ] {
            assert_eq!(flow.text_for_range(start, end, basis), visible);
            assert_eq!(
                crate::range_visible_text_for_basis(map.entries(), start, end, basis),
                visible
            );
        }
    }

    #[test]
    fn retains_unverified_headers_even_without_a_leading_text_control() {
        let header = [
            0x1c, 0x10, 13, 0, 0x8f, 29, 0x1f, 0xffff, 0, 13, 0, 0x10, 0x1f,
        ];
        let bytes: Vec<_> = header.iter().copied().flat_map(u16::to_be_bytes).collect();
        let map = map_document_text(&bytes);
        assert!(map.entries().is_empty());
        let flow = DocumentTextFlow::from_map("/DocumentText", &bytes, &map);
        assert_eq!(flow.events().len(), 1);
        let event = &flow.events()[0];
        assert_eq!(event.kind(), DocumentTextFlowKind::Record);
        assert_eq!(
            event.row_header_validation(),
            Some(RowHeaderValidation::FramedButUnverified(
                RowHeaderIssue::ItemCountOverrun
            ))
        );
        assert_eq!(event.code(), None);
        assert_eq!(event.raw_words(), header);
        assert_eq!(event.source_span(), flow.source_span());
    }

    #[test]
    fn source_flow_preserves_wrapping_repeated_records_and_opaque_fields_in_order() {
        let declaration = [
            0x001c, 0x0030, 12, 0, 2, 40, 0x7777, 0, 12, 0, 0x0030, 0x001f,
        ];
        let mut body = "BEFORE\n".encode_utf16().collect::<Vec<_>>();
        body.extend(declaration);
        body.extend(" A\nB😀\t".encode_utf16());
        body.extend(declaration);
        body.extend(" C".encode_utf16());
        body.push(0x000e);
        body.extend("AFTER".encode_utf16());
        let bytes = named_stream(&body, &declaration);
        let flow = DocumentTextFlow::from_map("/DocumentText", &bytes, &map_document_text(&bytes));
        let records = flow
            .events()
            .iter()
            .filter(|event| event.kind() == DocumentTextFlowKind::Record)
            .collect::<Vec<_>>();
        assert_eq!(records.len(), 2);
        assert!(
            records
                .iter()
                .all(|record| record.raw_words() == declaration)
        );
        let text = flow
            .events()
            .iter()
            .map(DocumentTextFlowEvent::text)
            .collect::<String>();
        assert_eq!(text, "BEFORE\n A\nB😀\t CAFTER");
        let mut cursor = 16;
        for event in flow.events() {
            assert_eq!(event.unit_start(), cursor);
            assert_eq!(event.source_span().byte_start(), cursor * 2);
            cursor = event.unit_end();
        }
        assert_eq!(cursor, 16 + body.len());
        assert_eq!(flow.source_span().byte_end(), 32 + body.len() * 2);
        // Unknown flags do not become cells or disappear during source parsing.
        assert!(table_candidates_from_document_text_controls(&flow, 0).is_empty());
    }

    #[test]
    fn source_flow_does_not_frame_a_record_using_bytes_beyond_declared_content() {
        let record = [0x001c, 0x0030, 12, 0, 2, 40, 0, 0, 12, 0, 0x0030, 0x001f];
        let bytes = named_stream(&record[..4], &record[4..]);
        let flow = DocumentTextFlow::from_map("/DocumentText", &bytes, &map_document_text(&bytes));
        assert!(
            flow.events()
                .iter()
                .all(|event| event.kind() != DocumentTextFlowKind::Record)
        );
        assert_eq!(flow.source_span().unit_end(), 20);
        assert_eq!(flow.events().last().unwrap().unit_end(), 20);
        assert_eq!(flow.events()[0].kind(), DocumentTextFlowKind::Control);
        assert_eq!(flow.events()[0].raw_words(), [0x001c]);
        assert_eq!(flow.events()[1].kind(), DocumentTextFlowKind::Opaque);
        assert_eq!(flow.events()[1].raw_words(), [0x0030, 12, 0]);
    }

    #[test]
    fn source_flow_keeps_embedded_record_markers_out_of_visible_events() {
        let header = [
            0x001c, 0x0010, 15, 0, 0x008f, 7, 40, 0, 0, 0x001f, 0x0041, 15, 0, 0x0010, 0x001f,
        ];
        let mut body = header.to_vec();
        body.extend("BODY".encode_utf16());
        let bytes = named_stream(&body, &[]);
        let flow = DocumentTextFlow::from_map("/DocumentText", &bytes, &map_document_text(&bytes));
        assert_eq!(flow.events().len(), 2);
        assert_eq!(flow.events()[0].raw_words(), header);
        assert_eq!(flow.events()[1].text(), "BODY");
        assert_eq!(flow.events()[1].unit_start(), 31);
    }
}
