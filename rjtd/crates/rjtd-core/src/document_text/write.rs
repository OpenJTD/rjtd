//! Experimental source editing. Coordinates are physical UTF-16 units in
//! DocumentText, never display, paragraph, scalar, or UTF-8 byte offsets.
use super::{
    DocumentTextElement, DocumentTextMap, DocumentTextMapKind, map_document_text,
    segments::write as storage, style_runs::write as styles,
};
use crate::{Error, Result};
use std::ops::Range;
mod borders;
mod character;
mod controls;
mod fields;
pub use fields::{JtdField, JtdFieldEdit, rewrite_field_caches};
mod footnote;
mod tables;
pub use borders::{JtdRulePreset, JtdTablePaint, read_table_paint, restyle_table_paint};
pub use controls::{
    JtdAfterSpace, JtdAlignment, JtdControlEdit, JtdLineSpacing, JtdParagraphFormat,
    JtdPictureMarker, JtdReading, rewrite_document_controls, rewrite_picture_markers,
};
pub use footnote::{bind_footnote_marker, create_footnote_streams};
pub use tables::{
    JtdCellSpec, JtdTableCellSource, JtdTableRowSource, JtdTableSource, JtdTableSpec,
    create_table_document_text, read_table_sources, rewrite_table_document_text,
};
mod lines;
pub use character::{
    JtdCharacterEdit, JtdCharacterProperties, JtdCharacterStyle, JtdColor, JtdFace, JtdScript,
    restyle_document_text, restyle_document_text_ranges,
};
#[cfg(test)]
mod tests;

/// A literal substitution, insertion (empty expected), or deletion (empty replacement).
/// Pass edits in original source order. The writer checks the original bytes.
#[derive(Debug, Clone, Copy)]
pub struct DocumentTextEdit<'a> {
    pub unit_start: usize,
    pub expected: &'a str,
    pub replacement: &'a str,
}

#[derive(Debug, Clone)]
pub(super) struct Shift {
    pub old: Range<usize>,
    pub new: Range<usize>,
}
impl Shift {
    pub fn boundary(shifts: &[Self], at: usize) -> Result<usize> {
        let i = shifts.partition_point(|s| s.old.end <= at);
        if let Some(s) = shifts.get(i)
            && at > s.old.start
        {
            if s.old.len() != s.new.len() {
                return Err(Error::Unsupported("replacement crosses a saved boundary"));
            }
            return Ok(s.new.start + (at - s.old.start));
        }
        Ok(if i == 0 {
            at
        } else {
            let s = &shifts[i - 1];
            s.new.end + (at - s.old.end)
        })
    }
}

/// A complete, reparsed DocumentText stream. Layout data outside this stream
/// must be handled by the container owner before publishing it.
pub struct RewrittenDocumentText {
    bytes: Vec<u8>,
    old_units: usize,
    new_units: usize,
    visible_units: Option<(usize, usize)>,
    surrogate_interiors: Vec<usize>,
    shifts: Vec<Shift>,
    removed_breaks: Vec<usize>,
    new_breaks: Vec<usize>,
}
impl RewrittenDocumentText {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn old_units(&self) -> usize {
        self.old_units
    }
    pub fn new_units(&self) -> usize {
        self.new_units
    }
    /// Relocate a verified body-relative source address. A position inside
    /// a replacement with a different length has no unique counterpart.
    pub fn rebase_unit_offset(&self, offset: usize) -> Result<usize> {
        if offset > self.old_units {
            return Err(invalid());
        }
        let mapped = Shift::boundary(&self.shifts, offset)?;
        if mapped > self.new_units {
            return Err(invalid());
        }
        Ok(mapped)
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

pub(super) fn check_limit(actual: usize, limit: usize) -> Result<()> {
    if actual > limit {
        return Err(Error::ResourceLimit {
            resource: "DocumentText output bytes",
            limit,
            actual,
        });
    }
    Ok(())
}

fn literal(s: &str) -> bool {
    s.chars().all(|ch| {
        matches!(ch, '\n' | '\t')
            || !ch.is_control() && !matches!(ch, '\u{ffff}' | '\u{fffe}' | '\u{fffc}')
    })
}

fn invalid() -> Error {
    Error::InvalidData("invalid DocumentText edit range or original text".into())
}

fn encoded(text: &str) -> impl Iterator<Item = u8> + '_ {
    text.encode_utf16().flat_map(u16::to_be_bytes)
}

fn visible_units(map: &DocumentTextMap) -> usize {
    map.entries()
        .iter()
        .filter(|e| {
            matches!(
                e.kind(),
                DocumentTextMapKind::TextRun | DocumentTextMapKind::InlineText
            )
        })
        .map(|e| e.text().encode_utf16().count())
        .sum()
}

pub(super) fn is_boundary(data: &[u8], at: usize) -> bool {
    !matches!(data.get(at * 2), Some(0xdc..=0xdf))
}

fn editable(map: &DocumentTextMap, range: &Range<usize>, value: &str) -> bool {
    let entries = map.entries();
    let i = entries.partition_point(|e| e.unit_end() < range.start);
    for (j, entry) in entries
        .iter()
        .enumerate()
        .skip(i)
        .take_while(|(_, e)| e.unit_start() <= range.start)
    {
        if range.end > entry.unit_end() {
            continue;
        }
        if entry.kind() == DocumentTextMapKind::TextRun {
            return true;
        }
        // Only a complete, previously validated adjacent ruby pair. Other
        // class-1 values may be fields, footnotes or hidden metadata.
        if range.start == entry.unit_start() + 1
            && range.end + 1 == entry.unit_end()
            && !value.is_empty()
            && !value.chars().any(char::is_control)
        {
            let base = match &entry.element {
                DocumentTextElement::InlineText(_) => Some(entry),
                DocumentTextElement::SkippedInlineText(_) => entry
                    .unit_start()
                    .checked_sub(10)
                    .and_then(|end| {
                        entries[..j].get(entries[..j].partition_point(|e| e.unit_end() < end))
                    })
                    .filter(|e| e.unit_end() + 10 == entry.unit_start()),
                _ => None,
            };
            if let Some(b) = base
                && let DocumentTextElement::InlineText(s) = &b.element
                && let Some(selector) = s.ruby_annotation_selector()
                && (b.unit_start() == entry.unit_start()
                    || (entry.unit_start() == b.unit_end() + 10
                        && entry.selector() == Some(selector)))
            {
                return true;
            }
        }
    }
    false
}

/// Encode a minimal named body and a style run covering all its literal units.
pub fn create_document_text(text: &str, limit: usize) -> Result<Vec<u8>> {
    if !literal(text) {
        return Err(Error::Unsupported("reserved characters in DocumentText"));
    }
    let n = text.encode_utf16().count();
    check_limit(n.saturating_mul(2), limit)?;
    let mut payload: Vec<u8> = encoded(text).collect();
    styles::push_run(&mut payload, n)?;
    let result = storage::new_named(n, payload, limit)?;
    if super::extract_document_sheet_text(&result)? != text {
        return Err(Error::InvalidData(
            "created DocumentText did not round trip".into(),
        ));
    }
    Ok(result)
}

/// Rewrite complete named or indexed bodies. Storage and style
/// lengths are counted independently. Reject damaged extents, stale edits,
/// split scalars, control records and overlapping original ranges.
pub fn rewrite_document_text(
    data: &[u8],
    edits: &[DocumentTextEdit<'_>],
    limit: usize,
) -> Result<RewrittenDocumentText> {
    check_limit(data.len(), limit)?;
    let (storage, parts) = match storage::parts(data) {
        Ok(value) => value,
        Err(error) => {
            let ordered = storage::order_indexed(data).ok_or(error)?;
            return rewrite_reordered(data, ordered, edits, limit);
        }
    };
    rewrite_ordered(data, storage, &parts, edits, limit)
}

// Only pure literal text can be moved without reinterpreting split frames.
// An edit must stay inside one original physical extent, even if a neighbor
// happens to contain the expected continuation in another part.
fn rewrite_reordered(
    data: &[u8],
    ordered: storage::OrderedBody,
    edits: &[DocumentTextEdit<'_>],
    limit: usize,
) -> Result<RewrittenDocumentText> {
    let (storage, parts) = storage::parts(&ordered.bytes)?;
    let source = map_document_text(&ordered.bytes);
    if !source.has_linear_source_order()
        || source
            .entries()
            .iter()
            .any(|e| e.kind() != DocumentTextMapKind::TextRun)
        || !source
            .entries()
            .iter()
            .flat_map(|e| encoded(e.text()))
            .eq(parts.iter().flat_map(|p| {
                ordered.bytes[p.start * 2..(p.start + p.units) * 2]
                    .iter()
                    .copied()
            }))
    {
        return Err(Error::Unsupported("non-literal fragmented QLST body"));
    }
    let mut converted = Vec::new();
    let mut previous = None;
    for edit in edits {
        let at = edit.unit_start;
        let i = ordered.positions.partition_point(|(range, _)| {
            range.end < at || !edit.expected.is_empty() && range.end == at
        });
        let (range, target) = ordered.positions.get(i).ok_or_else(invalid)?;
        let end = at
            .checked_add(edit.expected.encode_utf16().count())
            .ok_or_else(invalid)?;
        if previous.is_some_and(|p| at <= p)
            || at < range.start
            || end > range.end
            || (at == range.end
                && ordered
                    .positions
                    .get(i + 1)
                    .is_some_and(|(r, _)| r.start == at))
        {
            return Err(invalid());
        }
        previous = Some(at);
        converted.push(DocumentTextEdit {
            unit_start: target + (at - range.start),
            ..*edit
        });
    }
    converted.sort_unstable_by_key(|e| e.unit_start);
    let mut result = rewrite_ordered(&ordered.bytes, storage, &parts, &converted, limit)?;
    if result.bytes == ordered.bytes {
        result.bytes = data.to_vec();
    }
    Ok(result)
}

fn rewrite_ordered(
    data: &[u8],
    storage: storage::Storage<'_>,
    parts: &[storage::Part<'_>],
    edits: &[DocumentTextEdit<'_>],
    limit: usize,
) -> Result<RewrittenDocumentText> {
    let map = map_document_text(data);
    if !map.has_linear_source_order() {
        return Err(Error::Unsupported("fragmented DocumentText tokens"));
    }
    let mut old_units = 0;
    let mut new_units = 0;
    let mut shifts = Vec::new();
    let mut removed_breaks = Vec::new();
    let mut new_breaks = Vec::new();
    let mut surrogate_interiors = Vec::new();
    let mut payloads = Vec::new();
    let mut pending = edits.iter().peekable();
    let mut previous = None;
    let mut size = 0usize;
    for part in parts {
        let end = part.start + part.units;
        let mut cursor = part.start;
        let mut payload = Vec::new();
        let mut local = Vec::new();
        while let Some(edit) = pending.next_if(|e| e.unit_start <= end) {
            let start = edit.unit_start;
            let stop = start
                .checked_add(edit.expected.encode_utf16().count())
                .ok_or_else(invalid)?;
            if start < cursor
                || stop > end
                || previous == Some(start)
                || (start < end && !is_boundary(data, start))
                || (stop < end && !is_boundary(data, stop))
                || !data[start * 2..stop * 2]
                    .iter()
                    .copied()
                    .eq(encoded(edit.expected))
            {
                return Err(invalid());
            }
            if !literal(edit.replacement)
                || (part.units != 0 && !editable(&map, &(start..stop), edit.replacement))
            {
                return Err(Error::Unsupported("non-literal DocumentText edit"));
            }
            payload.extend(&data[cursor * 2..start * 2]);
            let n = edit.replacement.encode_utf16().count();
            check_limit(
                size.saturating_add(payload.len())
                    .saturating_add(n.saturating_mul(2)),
                limit,
            )?;
            let dest = payload.len() / 2;
            payload.extend(encoded(edit.replacement));
            local.push(Shift {
                old: start - part.start..stop - part.start,
                new: dest..dest + n,
            });
            for (i, u) in edit.expected.encode_utf16().enumerate() {
                if u == 10 {
                    removed_breaks.push(old_units + (start - part.start) + i + 1);
                }
            }
            for (i, u) in edit.replacement.encode_utf16().enumerate() {
                if u == 10 {
                    new_breaks.push(new_units + dest + i + 1);
                } else if (0xdc00..=0xdfff).contains(&u) {
                    surrogate_interiors.push(new_units + dest + i);
                }
            }
            shifts.push(Shift {
                old: old_units + (start - part.start)..old_units + (stop - part.start),
                new: new_units + dest..new_units + dest + n,
            });
            cursor = stop;
            previous = Some(start);
        }
        payload.extend(&data[cursor * 2..end * 2]);
        let n = payload.len() / 2;
        let tail = styles::rewrite(part.styles, part.units, &payload, &local)?;
        payload.extend(tail);
        size = size.saturating_add(payload.len());
        check_limit(size, limit)?;
        payloads.push((n, payload));
        old_units += part.units;
        new_units += n;
    }
    if pending.next().is_some() {
        return Err(invalid());
    }
    let bytes = storage::pack(storage, parts, payloads, limit)?;
    let (_, reparsed) = storage::parts(&bytes)?;
    let after = map_document_text(&bytes);
    if reparsed.len() != parts.len()
        || !after.has_linear_source_order()
        || !map
            .records()
            .iter()
            .map(|r| {
                let span = r.source_span();
                &data[span.byte_start()..span.byte_end()]
            })
            .eq(after.records().iter().map(|r| {
                let span = r.source_span();
                &bytes[span.byte_start()..span.byte_end()]
            }))
    {
        return Err(Error::InvalidData(
            "DocumentText record framing changed".into(),
        ));
    }
    let mut base = 0;
    let mut pending = shifts.iter().zip(edits).peekable();
    for part in &reparsed {
        while let Some((s, edit)) = pending.next_if(|(s, _)| s.new.start < base + part.units) {
            let start = part.start + (s.new.start - base);
            let end = start + s.new.len();
            if !s.new.is_empty()
                && (!editable(&after, &(start..end), edit.replacement)
                    || !bytes[start * 2..end * 2]
                        .iter()
                        .copied()
                        .eq(encoded(edit.replacement)))
            {
                return Err(Error::InvalidData("edited text did not round trip".into()));
            }
        }
        base += part.units;
    }
    if base != new_units || pending.any(|(s, _)| !s.new.is_empty()) {
        return Err(invalid());
    }
    Ok(RewrittenDocumentText {
        bytes,
        old_units,
        new_units,
        visible_units: Some((visible_units(&map), visible_units(&after))),
        surrogate_interiors,
        shifts,
        removed_breaks,
        new_breaks,
    })
}
