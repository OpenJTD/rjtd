//! One literal note and matching body marker. No link table extrapolation.
use super::*;
use rjtd_core::document_text::{bind_footnote_marker, create_footnote_streams};

const NOTE: &str = "/Footnote";
const LINK: &str = "/FootnoteLink";
fn unsupported() -> Error {
    Error::Unsupported("unsupported JTD footnote link or marker")
}

impl Document {
    /// Bind an existing literal *1 or change the text of the sole linked
    /// note. The position is the first visible unit of the body marker.
    pub fn prepare_original_footnote(
        &self,
        unit_start: usize,
        text: &str,
        limit: usize,
    ) -> Result<Vec<u8>> {
        let source = self.writable_source()?;
        check_size(source.bytes(), limit)?;
        if text.trim().is_empty()
            || text.chars().any(char::is_control)
            || text.chars().count() > 512
        {
            return Err(unsupported());
        }
        let entries = source.directory_entries()?;
        let (copy, marker) = match (stream_id(&entries, NOTE)?, stream_id(&entries, LINK)?) {
            (None, None) => {
                // Inline images also carry 0x10 in this slot. Only exclude
                // records already bound to a validated frame and payload.
                let images = self.image_frame_candidates();
                if self.document_text_flow().is_none_or(|f| {
                    f.events().iter().any(|e| {
                        e.record_class() == Some(0)
                            && e.raw_words().get(7) == Some(&0x10)
                            && !images
                                .iter()
                                .any(|frame| frame.record_span().unit_start() == e.unit_start())
                    })
                }) {
                    return Err(unsupported());
                }
                let (note, link) = create_footnote_streams(unit_start, text, limit)?;
                let body = self.rewrite_original(limit, &[], |body, _| {
                    bind_footnote_marker(body, unit_start, limit)
                })?;
                (
                    parse_document(&body)?
                        .related_streams(&[(NOTE.into(), note), (LINK.into(), link)], limit)?,
                    "*1".to_owned(),
                )
            }
            (Some(id), Some(_)) => {
                let notes = self.footnote_text_candidates();
                let [old] = notes.as_slice() else {
                    return Err(unsupported());
                };
                if old.body_marker_span().unit_start() + 1 != unit_start {
                    return Err(unsupported());
                }
                let raw = read(source, id, limit)?;
                let next = rewrite_document_text(
                    &raw,
                    &[DocumentTextEdit {
                        unit_start: 17 + old.note_anchor_offset() as usize,
                        expected: old.text(),
                        replacement: text,
                    }],
                    limit,
                )?;
                (
                    self.related_streams(&[(NOTE.into(), next.bytes().to_vec())], limit)?,
                    old.marker().to_owned(),
                )
            }
            _ => return Err(unsupported()),
        };
        let check = parse_document(&copy)?;
        let notes = check.footnote_text_candidates();
        if !matches!(notes.as_slice(), [n] if n.marker()==marker && n.text()==text)
            || self.plain_text() != check.plain_text()
        {
            return Err(Error::InvalidData("JTD footnote did not round trip".into()));
        }
        Ok(copy)
    }
}
