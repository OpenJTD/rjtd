use crate::{Document, DocumentTextFlowEvent, Inline, paragraph_by_index};

#[derive(Debug, Clone, Copy, Default)]
pub struct NativeParagraphAttributes {
    pub(crate) first_mm100: u16,
    pub(crate) continuing_mm100: u16,
    pub(crate) after_permille: u16,
}

pub(crate) fn native_paragraph_attributes(
    event: &DocumentTextFlowEvent,
) -> Option<NativeParagraphAttributes> {
    let words = event.verified_row_words()?;
    let (offset, after) = match words.len() {
        17 if words.get(3..7) == Some(&[0, 0x26, 5, 1]) => (0, 0),
        25 if words.get(3..11) == Some(&[0, 0x22, 2, 0, 0, 0x23, 2, 0])
            && words.get(12..15) == Some(&[0x26, 5, 1]) =>
        {
            (8, words[11])
        }
        _ => return None,
    };
    let mut attributes = native_indent_fields(&words[6 + offset..11 + offset])?;
    if after > 2000 {
        return None;
    }
    attributes.after_permille = after;
    Some(attributes)
}

pub(crate) fn native_indent_fields(fields: &[u16]) -> Option<NativeParagraphAttributes> {
    let &[
        1,
        continuing_mm100 @ 0..=10_000,
        0,
        first_mm100 @ 0..=10_000,
        0,
    ] = fields
    else {
        return None;
    };
    Some(NativeParagraphAttributes {
        first_mm100,
        continuing_mm100,
        after_permille: 0,
    })
}

pub(crate) fn native_paragraph_source_bounds(
    document: &Document,
    index: usize,
) -> Option<(usize, usize)> {
    let paragraph = paragraph_by_index(document, index)?;
    let mut spans = paragraph
        .inlines()
        .iter()
        .filter_map(|inline| match inline {
            Inline::Text(run) => run.source_span(),
            _ => None,
        });
    let first = spans.next()?;
    let last = spans.next_back().unwrap_or(first);
    Some((first.unit_start(), last.unit_end()))
}

#[cfg(feature = "rendering")]
pub(crate) fn native_paragraph_attrs_for_index(
    document: &Document,
    index: usize,
) -> NativeParagraphAttributes {
    document
        .paragraph_attribute_candidate(index)
        .unwrap_or_default()
}

impl Document {
    /// Exact observed paragraph attributes, without the renderer's zero fallback.
    pub fn paragraph_attribute_candidate(&self, index: usize) -> Option<NativeParagraphAttributes> {
        let (start, _) = native_paragraph_source_bounds(self, index)?;
        self.document_text_flow()?
            .event_ending_at(start)
            .and_then(native_paragraph_attributes)
    }
}
impl NativeParagraphAttributes {
    pub fn first_indent_mm100(self) -> u16 {
        self.first_mm100
    }
    pub fn continuing_indent_mm100(self) -> u16 {
        self.continuing_mm100
    }
    pub fn after_spacing_permille(self) -> u16 {
        self.after_permille
    }
}
