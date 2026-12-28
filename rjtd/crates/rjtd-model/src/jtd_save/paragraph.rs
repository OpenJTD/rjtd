//! A paragraph projection can omit separators or contain inline values.
//! Map only changed literal slices back to exact source runs in that case.
use super::*;
use crate::Paragraph;

const UNSUPPORTED: &str = "paragraph change does not map to one original JTD literal";

fn position(p: &Paragraph, from: usize, expected: &str) -> Result<usize> {
    let mut offset = 0;
    for item in p.inlines() {
        let text = match item {
            Inline::Text(t) => t.text(),
            Inline::Ruby(r) => r.base_text(),
            Inline::Unknown(_) => continue,
        };
        let end = offset + text.len();
        if let Inline::Text(run) = item
            && from >= offset
            && from + expected.len() <= end
            && let Some(span) = run.source_span()
            && text.encode_utf16().count() == span.unit_end() - span.unit_start()
            && let Some(prefix) = text.get(..from - offset)
        {
            return Ok(span.unit_start() + prefix.encode_utf16().count());
        }
        offset = end;
    }
    Err(Error::Unsupported(UNSUPPORTED))
}

fn annotations(blocks: &[Block]) -> impl Iterator<Item = (&str, &str, u16, &crate::UnknownObject)> {
    blocks
        .iter()
        .filter_map(|block| match block {
            Block::Paragraph(p) => Some(p.inlines()),
            _ => None,
        })
        .flatten()
        .filter_map(|item| match item {
            Inline::Ruby(r) => Some((
                r.base_text(),
                r.annotation_text(),
                r.annotation_selector(),
                r.annotation_source(),
            )),
            _ => None,
        })
}

pub(super) fn save(doc: &Document, original: &[Block], limit: usize) -> Result<Vec<u8>> {
    if doc.blocks().len() != original.len() {
        return Err(Error::Unsupported(UNSUPPORTED));
    }
    let mut changed = Vec::new();
    for (before, after) in original.iter().zip(doc.blocks()) {
        if before == after {
            continue;
        }
        let (Block::Paragraph(p), Block::Paragraph(q)) = (before, after) else {
            return Err(Error::Unsupported(UNSUPPORTED));
        };
        if p.style() != q.style()
            || !q
                .inlines()
                .iter()
                .all(|i| matches!(i, Inline::Text(t) if t.style().is_none()))
        {
            return Err(Error::Unsupported(UNSUPPORTED));
        }
        let a: String = p.visible_text_fragments().collect();
        let b: String = q.visible_text_fragments().collect();
        if a != b {
            let (from, expected, replacement) = difference(&a, &b);
            changed.push((
                position(p, from, expected)?,
                expected.to_owned(),
                replacement.to_owned(),
            ));
        }
    }
    if changed.is_empty() {
        return Err(Error::Unsupported(UNSUPPORTED));
    }
    let edits: Vec<_> = changed
        .iter()
        .map(|(unit_start, expected, replacement)| DocumentTextEdit {
            unit_start: *unit_start,
            expected,
            replacement,
        })
        .collect();
    let bytes = doc.prepare_original_text_edits(&edits, limit)?;
    let reopened = parse_document(&bytes)?;
    if reopened.blocks().len() != original.len()
        || doc.plain_text() != reopened.plain_text()
        || !annotations(original).eq(annotations(reopened.blocks()))
        || doc.unknown_objects() != reopened.unknown_objects()
    {
        return Err(Error::Unsupported(
            "paragraph change altered JTD projection or annotations",
        ));
    }
    Ok(bytes)
}
