use super::{
    DocumentTextStyleDiagnostic, DocumentTextStyleEvent, DocumentTextStyleSection,
    DocumentTextStyleTypedValue, parse_document_text_style_section,
};

const PROPERTY_SLOT_COUNT: usize = 21;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentTextResolvedStyle {
    values: [Option<DocumentTextStyleTypedValue>; PROPERTY_SLOT_COUNT],
    invalid_properties: u32,
}

impl Default for DocumentTextResolvedStyle {
    fn default() -> Self {
        Self {
            values: [None; PROPERTY_SLOT_COUNT],
            invalid_properties: 0,
        }
    }
}

impl DocumentTextResolvedStyle {
    pub fn value(self, property_id: u8) -> Option<DocumentTextStyleTypedValue> {
        self.values.get(usize::from(property_id)).copied().flatten()
    }

    fn apply(&mut self, property_id: u8, value: Option<DocumentTextStyleTypedValue>) {
        if let Some(slot) = self.values.get_mut(usize::from(property_id)) {
            *slot = value;
            let mask = 1_u32 << property_id;
            if value.is_some() {
                self.invalid_properties &= !mask;
            } else {
                self.invalid_properties |= mask;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DocumentTextResolvedStyleSpan {
    source_unit_start: usize,
    source_unit_end: usize,
    style: DocumentTextResolvedStyle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentTextStyleResolver {
    section_present: bool,
    content_unit_count: u32,
    style_start: usize,
    event_count: usize,
    truncated: bool,
    diagnostics: Vec<DocumentTextStyleDiagnostic>,
    spans: Vec<DocumentTextResolvedStyleSpan>,
}

impl DocumentTextStyleResolver {
    pub fn from_document_text_bytes(bytes: &[u8]) -> Self {
        let section = parse_document_text_style_section(bytes);
        Self::from_style_section(bytes.len(), &section)
    }

    /// Resolve each contiguous QLST segment against its own style extent.
    /// Counts cover all segments, style_start is the first tail. No style
    /// crosses a physical gap, and an incomplete tail rejects the entire map.
    pub fn from_qlst_bytes(bytes: &[u8]) -> Option<Self> {
        Self::from_parts(bytes, crate::document_text::segments::qlst_parts(bytes)?)
    }

    /// Frame IDs need not follow storage order. Resolve the bounded runs
    /// in physical order, leaving empty text frames without source spans.
    pub fn from_layout_box_bytes(bytes: &[u8], frame_count: usize) -> Option<Self> {
        let boxes = crate::document_text::segments::layout_box_parts(bytes, frame_count)?;
        let mut parts: Vec<_> = boxes
            .into_iter()
            .filter_map(|p| {
                let span = p.body?;
                (span.unit_start() < span.unit_end()).then_some((span, p.end))
            })
            .collect();
        parts.sort_unstable_by_key(|(s, _)| s.unit_start());
        Self::from_parts(bytes, parts)
    }

    fn from_parts(
        bytes: &[u8],
        parts: Vec<(crate::document_text::DocumentTextSourceSpan, usize)>,
    ) -> Option<Self> {
        let mut result: Option<Self> = None;
        for (span, limit) in parts {
            let count = u32::try_from(span.unit_end() - span.unit_start()).ok()?;
            let section = super::parser::parse_style_body(
                bytes.get(..limit)?,
                span.byte_end(),
                count,
                span.unit_start(),
                Vec::new(),
            );
            if section.truncated()
                || !section.diagnostics().is_empty()
                || !section.terminal_bytes().is_empty()
                || !section.trailing_bytes().is_empty()
            {
                return None;
            }
            let part = Self::from_style_section(limit, &section);
            if part.spans.last()?.source_unit_end != span.unit_end() {
                return None;
            }
            if let Some(all) = &mut result {
                all.content_unit_count = all.content_unit_count.checked_add(count)?;
                all.event_count += part.event_count;
                all.spans.extend(part.spans);
            } else {
                result = Some(part);
            }
        }
        result
    }

    fn from_style_section(bytes_len: usize, section: &DocumentTextStyleSection) -> Self {
        let mut spans = Vec::with_capacity(section.events().len());
        let mut style = DocumentTextResolvedStyle::default();
        for event in section.events() {
            match event {
                DocumentTextStyleEvent::Run(run) => {
                    spans.push(DocumentTextResolvedStyleSpan {
                        source_unit_start: run.source_span().unit_start(),
                        source_unit_end: run.source_span().unit_end(),
                        style,
                    });
                }
                DocumentTextStyleEvent::PropertyChange(change) => {
                    for property in change.properties() {
                        style.apply(property.property_id(), property.typed_value());
                    }
                    spans.push(DocumentTextResolvedStyleSpan {
                        source_unit_start: change.source_span().unit_start(),
                        source_unit_end: change.source_span().unit_end(),
                        style,
                    });
                }
            }
        }
        Self {
            section_present: section.style_start() < bytes_len && !section.events().is_empty(),
            content_unit_count: section.content_unit_count(),
            style_start: section.style_start(),
            event_count: section.events().len(),
            truncated: section.truncated(),
            diagnostics: section.diagnostics().to_vec(),
            spans,
        }
    }

    /// Covered UTF-16 ranges, in source order. Consecutive ranges may
    /// carry identical states when an event is followed by a length run.
    pub fn source_ranges(&self) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
        self.spans
            .iter()
            .filter(|s| s.source_unit_start < s.source_unit_end)
            .map(|s| s.source_unit_start..s.source_unit_end)
    }

    pub fn style_at_unit(&self, source_unit: usize) -> Option<DocumentTextResolvedStyle> {
        let end = self
            .spans
            .partition_point(|span| span.source_unit_start <= source_unit);
        self.spans
            .get(end.checked_sub(1)?)
            .filter(|span| source_unit < span.source_unit_end)
            .map(|span| span.style)
    }

    pub fn uniform_value_in_range(
        &self,
        source_unit_start: usize,
        source_unit_end: usize,
        property_id: u8,
    ) -> Option<DocumentTextStyleTypedValue> {
        self.uniform_optional_value_in_range(source_unit_start, source_unit_end, property_id)
            .flatten()
    }

    /// Distinguishes a uniformly unset property from mixed or uncovered source ranges.
    /// Callers may apply document defaults only to the uniformly unset case.
    pub fn uniform_optional_value_in_range(
        &self,
        source_unit_start: usize,
        source_unit_end: usize,
        property_id: u8,
    ) -> Option<Option<DocumentTextStyleTypedValue>> {
        if source_unit_start >= source_unit_end
            || property_id == 0
            || usize::from(property_id) >= PROPERTY_SLOT_COUNT
        {
            return None;
        }
        let first = self
            .spans
            .partition_point(|span| span.source_unit_end <= source_unit_start);
        let spans = &self.spans[first..];
        let first_style = spans.first()?.style;
        let invalid_mask = 1_u32 << property_id;
        if first_style.invalid_properties & invalid_mask != 0 {
            return None;
        }
        let expected = first_style.value(property_id);
        let mut covered_until = source_unit_start;
        for span in spans
            .iter()
            .take_while(|span| span.source_unit_start < source_unit_end)
        {
            if span.source_unit_start > covered_until
                || span.style.invalid_properties & invalid_mask != 0
                || span.style.value(property_id) != expected
            {
                return None;
            }
            covered_until = covered_until.max(span.source_unit_end.min(source_unit_end));
            if covered_until == source_unit_end {
                return Some(expected);
            }
        }
        None
    }

    pub fn section_present(&self) -> bool {
        self.section_present
    }

    pub fn content_unit_count(&self) -> u32 {
        self.content_unit_count
    }

    pub fn style_start(&self) -> usize {
        self.style_start
    }

    pub fn event_count(&self) -> usize {
        self.event_count
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }

    pub fn diagnostics(&self) -> &[DocumentTextStyleDiagnostic] {
        &self.diagnostics
    }
}
