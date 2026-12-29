//! Experimental JTD writing from retained sources. Reusing an original
//! container is intentional: regenerating it would discard unmodeled streams.
use crate::{
    Block, Document, DocumentTextEdit, Inline, JtdCharacterStyle, Metadata, SourceContainer,
    SourceContainerOrigin, parse_document,
};
use rjtd_core::container::{
    CfbDirectoryEntry, CfbDirectoryEntryKind, CfbStreamReplacement,
    create_document_text_cfb_with_limit, rewrite_cfb_streams_with_limit,
    rewrite_jtd_with_additions,
};
use rjtd_core::document_text::{
    COMPRESSED_DOCUMENT_PATH, DOCUMENT_TEXT_PATH, DocumentTextMapKind, RewrittenDocumentText,
    create_document_text, read_document_text_payload, restyle_document_text, rewrite_document_text,
};
use rjtd_core::{Error, Result};

mod fields;
mod font;
mod footnote;
#[cfg(feature = "bitmap-images")]
mod image;
#[cfg(feature = "bitmap-images")]
pub use image::JtdPicture;
mod layout;
mod lines;
pub use lines::JtdLineStart;
mod paragraph;
mod running;
pub use font::{JtdFontEdit, JtdStyleEdit};
pub use layout::JtdPageSetup;
pub use running::JtdRunningText;
#[cfg(test)]
mod tests;

fn check_size(bytes: &[u8], limit: usize) -> Result<()> {
    if bytes.len() > limit {
        return Err(Error::ResourceLimit {
            resource: "JTD output bytes",
            limit,
            actual: bytes.len(),
        });
    }
    Ok(())
}

fn stream_id(entries: &[CfbDirectoryEntry], name: &str) -> Result<Option<usize>> {
    let mut found = entries
        .iter()
        .filter(|e| e.path().is_some_and(|p| p.eq_ignore_ascii_case(name)));
    let Some(entry) = found.next() else {
        return Ok(None);
    };
    if entry.kind() != CfbDirectoryEntryKind::Stream
        || entry.path() != Some(name)
        || found.next().is_some()
    {
        return Err(Error::Unsupported("ambiguous JTD stream identity"));
    }
    Ok(Some(entry.id()))
}

fn read(source: &SourceContainer, id: usize, limit: usize) -> Result<Vec<u8>> {
    let snapshot = source.read_stream_with_limit(id, limit)?;
    if !snapshot.is_complete() {
        return Err(Error::InvalidData("incomplete JTD source stream".into()));
    }
    Ok(snapshot.bytes().to_vec())
}

fn verify(bytes: Vec<u8>, expected: &[u8], original: Option<&Document>) -> Result<Vec<u8>> {
    let reopened = parse_document(&bytes)?;
    if reopened
        .document_text_flow()
        .is_none_or(|f| f.source() != DOCUMENT_TEXT_PATH)
        || crate::document_text_raw_stream(&reopened) != Some(expected)
    {
        return Err(Error::InvalidData(
            "JTD body did not survive reopening".into(),
        ));
    }
    // Moving a frame's source position is valid. Losing its association
    // with the original image is not, even when its payload still exists.
    if let Some(doc) = original {
        let notes = doc.footnote_text_candidates();
        if !notes.is_empty() {
            let check = reopened.footnote_text_candidates();
            if !notes
                .iter()
                .map(|n| (n.marker(), n.text()))
                .eq(check.iter().map(|n| (n.marker(), n.text())))
            {
                return Err(Error::Unsupported("edit loses the original footnote link"));
            }
        }
        let binding = |frame: crate::DocumentImageFrameCandidate| {
            (
                frame.mode(),
                frame.image_index(),
                frame.payload_index(),
                frame.geometry_mm100(),
                frame.wrap_margin_mm100(),
            )
        };
        let before = doc.image_frame_candidates();
        if !before.is_empty()
            && !before
                .into_iter()
                .map(binding)
                .eq(reopened.image_frame_candidates().into_iter().map(binding))
        {
            return Err(Error::Unsupported(
                "text edit loses the original image frame association",
            ));
        }
    }
    Ok(bytes)
}

impl Document {
    /// Create a named body with editable grids, replacing tabs and LF row
    /// separators with native row rules and cell intervals. No sidecar data.
    pub fn create_jtd_with_tables(
        text: &str,
        tables: &[crate::JtdTableSpec],
        limit: usize,
    ) -> Result<Vec<u8>> {
        let stream = rjtd_core::document_text::create_table_document_text(text, tables, limit)?;
        verify(
            create_document_text_cfb_with_limit(&stream, limit)?,
            &stream,
            None,
        )
    }

    /// Checked table coordinates, including empty and covered cells.
    /// A different rule, continuation or metadata profile returns None.
    pub fn editable_table_sources(&self) -> Option<Vec<crate::JtdTableSource>> {
        let flow = self.document_text_flow()?;
        if !flow.events().iter().any(|e| e.record_class() == Some(48)) {
            return Some(Vec::new());
        }
        rjtd_core::document_text::read_table_sources(crate::document_text_raw_stream(self)?)
    }

    /// Explicit stroke sets on fully identified grid junctions.
    pub fn editable_table_paints(&self) -> Option<Vec<Option<crate::JtdTablePaint>>> {
        rjtd_core::document_text::read_table_paint(crate::document_text_raw_stream(self)?)
    }

    /// One optional update per recognized grid. None retains its existing
    /// paint. Restore the original character properties after each junction.
    pub fn prepare_original_table_paints(
        &self,
        edits: &[Option<crate::JtdTablePaint>],
        limit: usize,
    ) -> Result<Vec<u8>> {
        self.rewrite_original(limit, &[], |body, _| {
            rjtd_core::document_text::restyle_table_paint(body, edits, limit)
        })
    }

    /// Generate a minimal, experimental single-body JTD. Input uses LF breaks.
    /// Native Ichitaro compatibility and page layout are not established.
    pub fn create_plain_jtd(text: &str, max_output_bytes: usize) -> Result<Vec<u8>> {
        let stream = create_document_text(text, max_output_bytes)?;
        verify(
            create_document_text_cfb_with_limit(&stream, max_output_bytes)?,
            &stream,
            None,
        )
    }

    /// Prepare changes against the immutable original, without applying any
    /// in-memory edits. Use original DocumentText UTF-16 positions. Existing
    /// layout caches may still require native reflow. Save to a separate file.
    pub fn prepare_original_text_edits(
        &self,
        edits: &[DocumentTextEdit<'_>],
        max_output_bytes: usize,
    ) -> Result<Vec<u8>> {
        self.rewrite_original(max_output_bytes, &[], |stream, _| {
            rewrite_document_text(stream, edits, max_output_bytes)
        })
    }

    /// Prepare one character attribute change without applying unrelated edits.
    /// The expected literal must match the original UTF-16 range exactly.
    pub fn prepare_original_character_style(
        &self,
        unit_start: usize,
        expected: &str,
        style: JtdCharacterStyle,
        max_output_bytes: usize,
    ) -> Result<Vec<u8>> {
        if let JtdCharacterStyle::FontId(id)
        | JtdCharacterStyle::Properties(crate::JtdCharacterProperties {
            font_id: Some(id),
            ..
        }) = style
        {
            let mut matching = self
                .fonts()
                .iter()
                .filter(|font| font.source_stream() == "/Font" && font.id() == id && id < 0xfffd);
            if matching
                .next()
                .is_none_or(|font| font.name().trim().is_empty())
                || matching.next().is_some()
            {
                return Err(Error::Unsupported("missing or ambiguous original font ID"));
            }
        }
        self.rewrite_original(max_output_bytes, &[], |stream, _| {
            restyle_document_text(stream, unit_start, expected, style, max_output_bytes)
        })
    }

    /// Apply class-10 paragraph changes or wrap/replace/remove paired ruby.
    /// Positions are measured in the unmodified DocumentText stream.
    pub fn prepare_original_control_edits(
        &self,
        edits: &[crate::JtdControlEdit<'_>],
        limit: usize,
    ) -> Result<Vec<u8>> {
        self.rewrite_original(limit, &[], |body, _| {
            rjtd_core::document_text::rewrite_document_controls(body, edits, limit)
        })
    }

    fn rewrite_original(
        &self,
        max_output_bytes: usize,
        font_edits: &[JtdFontEdit<'_>],
        write: impl FnOnce(&[u8], &[u16]) -> Result<RewrittenDocumentText>,
    ) -> Result<Vec<u8>> {
        let source = self.writable_source()?;
        let outer = &self.source_containers()[0];
        check_size(outer.bytes(), max_output_bytes)?;
        check_size(source.bytes(), max_output_bytes)?;
        if self
            .document_text_flow()
            .is_none_or(|f| f.source() != DOCUMENT_TEXT_PATH)
        {
            return Err(Error::Unsupported(
                "JTD edit requires a primary DocumentText body",
            ));
        }
        let entries = source.directory_entries()?;
        if stream_id(&entries, COMPRESSED_DOCUMENT_PATH)?.is_some() {
            return Err(Error::Unsupported("ambiguous compressed body"));
        }
        let id = stream_id(&entries, DOCUMENT_TEXT_PATH)?
            .ok_or(Error::Unsupported("missing DocumentText"))?;
        let original = read(source, id, max_output_bytes)?;
        let fonts =
            self.prepare_fonts(source, &entries, &original, font_edits, max_output_bytes)?;
        let rewritten = write(&original, &fonts.ids)?;
        if original == rewritten.bytes() && fonts.before == fonts.after {
            return Ok(outer.bytes().to_vec());
        }
        let mut changes = vec![CfbStreamReplacement {
            directory_id: id,
            expected: &original,
            replacement: rewritten.bytes(),
        }];
        let old_note;
        let mut new_note;
        if rewritten.bytes() != original
            && let Some(directory_id) = stream_id(&entries, "/FootnoteLink")?
        {
            let notes = self.footnote_text_candidates();
            if let [note] = notes.as_slice() {
                let offset = note.body_record_offset();
                let next = rewritten.rebase_unit_offset(offset as usize)?;
                if next != offset as usize {
                    old_note = read(source, directory_id, max_output_bytes)?;
                    if old_note.len() != 44 || old_note[18..22] != offset.to_be_bytes() {
                        return Err(Error::Unsupported("ambiguous JTD footnote link"));
                    }
                    new_note = old_note.clone();
                    new_note[18..22].copy_from_slice(
                        &u32::try_from(next)
                            .map_err(|_| Error::Unsupported("footnote address overflow"))?
                            .to_be_bytes(),
                    );
                    changes.push(CfbStreamReplacement {
                        directory_id,
                        expected: &old_note,
                        replacement: &new_note,
                    });
                }
            } else if rewritten.old_units() != rewritten.new_units() {
                return Err(Error::Unsupported("unknown JTD footnote link profile"));
            }
        }
        let old_lines;
        let mut new_lines;
        if let Some(lines) = stream_id(&entries, "/LineMark")? {
            old_lines = read(source, lines, max_output_bytes)?;
            let pages = stream_id(&entries, rjtd_core::layout_mark::PAGE_MARK_PATH)?
                .map(|id| read(source, id, max_output_bytes))
                .transpose()?;
            new_lines = rewritten.rebase_line_mark_with_pages(
                &old_lines,
                pages.as_deref(),
                max_output_bytes,
            )?;
            crate::rebase_manuscript_tail(self, &original, &rewritten, &old_lines, &mut new_lines)?;
            if old_lines != new_lines {
                changes.push(CfbStreamReplacement {
                    directory_id: lines,
                    expected: &old_lines,
                    replacement: &new_lines,
                });
            }
        }
        let bytes = if fonts.before != fonts.after && fonts.directory_id.is_none() {
            rewrite_jtd_with_additions(
                source.bytes(),
                &changes,
                &[("/Font", &fonts.after)],
                max_output_bytes,
            )?
        } else {
            if let Some(directory_id) = fonts.directory_id
                && fonts.before != fonts.after
            {
                changes.push(CfbStreamReplacement {
                    directory_id,
                    expected: &fonts.before,
                    replacement: &fonts.after,
                });
            }
            rewrite_jtd_with_additions(source.bytes(), &changes, &[], max_output_bytes)?
        };
        let result = self.rewrap(source, bytes, max_output_bytes)?;
        if !font_edits.is_empty()
            && rjtd_core::font_stream::read_font_stream(&result)?.bytes() != fonts.after
        {
            return Err(Error::InvalidData(
                "JTD Font stream did not round trip".into(),
            ));
        }
        verify(result, rewritten.bytes(), Some(self))
    }

    /// Save the supplied complete literal body, retaining the original
    /// container. The text includes real LF breaks, with no synthetic final LF.
    /// Use explicit source edits if the replacement crosses a control or record.
    pub fn save_jtd_with_text(&self, text: &str, max_output_bytes: usize) -> Result<Vec<u8>> {
        let source = self
            .source_containers()
            .first()
            .ok_or(Error::Unsupported("no source for text replacement"))?;
        check_size(source.bytes(), max_output_bytes)?;
        let payload = read_document_text_payload(source.bytes())?;
        let old = crate::document_text_with_source_breaks(&payload);
        if text == old {
            return Ok(source.bytes().to_vec());
        }
        let map = payload.text_map();
        use rjtd_core::document_text::DocumentTextMapSource;
        if payload.source_name() != DOCUMENT_TEXT_PATH
            || (!map.has_linear_source_order()
                && map.logical_entries().any(|(_, source)| {
                    !matches!(source, DocumentTextMapSource::Contiguous(e)
                    if e.kind() == DocumentTextMapKind::TextRun)
                }))
        {
            return Err(Error::Unsupported(
                "whole text requires unambiguous DocumentText ranges",
            ));
        }
        let digits = self.tatechuyoko_candidates();
        let mut edits = Vec::new();
        let mut parts = map
            .logical_entries()
            .filter_map(|(_, source)| match source {
                DocumentTextMapSource::Contiguous(e) => Some(e),
                DocumentTextMapSource::Fragmented(_) => None,
            })
            .filter(|e| {
                matches!(
                    e.kind(),
                    DocumentTextMapKind::TextRun | DocumentTextMapKind::InlineText
                ) || e.kind() == DocumentTextMapKind::SkippedInlineText
                    && crate::DocumentTatechuyokoCandidate::for_skipped_inline(&digits, e).is_some()
            });
        let mut current = parts.next();
        let mut base = 0usize;
        let mut source_unit = 0;
        let mut consumed = 0;
        let mut add = |offset: usize, old, new| -> Result<()> {
            if old == new {
                return Ok(());
            }
            let (prefix, expected, replacement) = difference(old, new);
            let from = offset + prefix;
            while let Some(entry) = current {
                let end = base + entry.text().len();
                if from < end
                    || from == end
                        && expected.is_empty()
                        && entry.kind() == DocumentTextMapKind::TextRun
                {
                    break;
                }
                base = end;
                current = parts.next();
                consumed = 0;
            }
            let at = if let Some(e) = current {
                if e.kind() != DocumentTextMapKind::TextRun
                    || from + expected.len() > base + e.text().len()
                {
                    return Err(Error::Unsupported("text change crosses JTD controls"));
                }
                if consumed == 0 {
                    source_unit = e.unit_start();
                }
                let leading = e
                    .text()
                    .get(consumed..from - base)
                    .ok_or(Error::Unsupported("invalid text boundary"))?;
                consumed = from - base;
                source_unit += leading.encode_utf16().count();
                source_unit
            } else if from == 0
                && map
                    .content_span()
                    .is_some_and(|s| s.unit_start() == s.unit_end())
            {
                16
            } else {
                return Err(Error::Unsupported("no literal text range for JTD edit"));
            };
            edits.push(DocumentTextEdit {
                unit_start: at,
                expected,
                replacement,
            });
            Ok(())
        };
        if old.matches('\n').count() == text.matches('\n').count() {
            let mut start = 0;
            for (a, b) in old.split('\n').zip(text.split('\n')) {
                add(start, a, b)?;
                start += a.len() + 1;
            }
        } else {
            add(0, &old, text)?;
        }
        if !map.has_linear_source_order() {
            edits.sort_unstable_by_key(|edit| edit.unit_start);
        }
        let bytes = self.prepare_original_text_edits(&edits, max_output_bytes)?;
        if crate::document_text_with_source_breaks(&read_document_text_payload(&bytes)?) != text {
            return Err(Error::InvalidData(
                "saved JTD differs from requested body".into(),
            ));
        }
        Ok(bytes)
    }

    /// Serialize supported literal paragraph edits. No-op saves retain exact
    /// source bytes. Reject changes that cannot be represented by literal text.
    pub fn save_jtd(&self, max_output_bytes: usize) -> Result<Vec<u8>> {
        let Some(source) = self.source_containers().first() else {
            if self != &Self::new(Metadata::default(), self.blocks.clone()) {
                return Err(Error::Unsupported(
                    "new JTD with non-text metadata or objects",
                ));
            }
            return Self::create_plain_jtd(&body(self.blocks())?, max_output_bytes);
        };
        check_size(source.bytes(), max_output_bytes)?;
        let mut original = parse_document(source.bytes())?;
        if self == &original {
            return Ok(source.bytes().to_vec());
        }
        let old_blocks = std::mem::replace(&mut original.blocks, self.blocks.clone());
        if self != &original {
            return Err(Error::Unsupported(
                "model differs from original outside literal paragraphs",
            ));
        }
        drop(original);
        if let (Ok(old), Ok(new)) = (body(&old_blocks), body(self.blocks()))
            && old
                == crate::document_text_with_source_breaks(&read_document_text_payload(
                    source.bytes(),
                )?)
        {
            return self.save_jtd_with_text(&new, max_output_bytes);
        }
        paragraph::save(self, &old_blocks, max_output_bytes)
    }
}

fn body(blocks: &[Block]) -> Result<String> {
    let mut text = String::new();
    for (index, block) in blocks.iter().enumerate() {
        let Block::Paragraph(p) = block else {
            return Err(Error::Unsupported("opaque JTD block edits"));
        };
        if p.style().is_some() {
            return Err(Error::Unsupported("paragraph style edits"));
        }
        if index > 0 {
            text.push('\n');
        }
        for item in p.inlines() {
            match item {
                Inline::Text(t) if t.style().is_none() => text.push_str(t.text()),
                _ => return Err(Error::Unsupported("non-literal paragraph edit")),
            }
        }
    }
    Ok(text)
}

fn difference<'a>(old: &'a str, new: &'a str) -> (usize, &'a str, &'a str) {
    let prefix: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|&(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let (a, b) = (&old[prefix..], &new[prefix..]);
    let suffix: usize = a
        .chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(|&(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    (prefix, &a[..a.len() - suffix], &b[..b.len() - suffix])
}

impl Document {
    fn writable_source(&self) -> Result<&SourceContainer> {
        let source = match self.source_containers() {
            [s] if s.origin() == &SourceContainerOrigin::Input => s,
            [outer, inner]
                if outer.origin() == &SourceContainerOrigin::Input
                    && matches!(
                        inner.origin(),
                        SourceContainerOrigin::Decompressed {
                            parent_container_index: 0,
                            stream_path
                        } if stream_path == COMPRESSED_DOCUMENT_PATH
                    ) =>
            {
                inner
            }
            _ => return Err(Error::Unsupported("unrecognized JTD container nesting")),
        };
        Ok(source)
    }
    fn rewrap(
        &self,
        source: &SourceContainer,
        bytes: Vec<u8>,
        max_output_bytes: usize,
    ) -> Result<Vec<u8>> {
        let outer = &self.source_containers()[0];
        let result = if self.source_containers().len() == 2 {
            let outer_entries = outer.directory_entries()?;
            if stream_id(&outer_entries, DOCUMENT_TEXT_PATH)?.is_some() {
                return Err(Error::Unsupported("conflicting outer DocumentText"));
            }
            let directory_id = stream_id(&outer_entries, COMPRESSED_DOCUMENT_PATH)?
                .ok_or(Error::Unsupported("missing compressed JTD stream"))?;
            let wrapper = read(outer, directory_id, max_output_bytes)?;
            let compressed = rjtd_core::compressed_document::recompress_just_document_with_limit(
                &wrapper,
                source.bytes(),
                &bytes,
                max_output_bytes,
            )?;
            rewrite_cfb_streams_with_limit(
                outer.bytes(),
                &[CfbStreamReplacement {
                    directory_id,
                    expected: &wrapper,
                    replacement: &compressed,
                }],
                max_output_bytes,
            )?
        } else if crate::document_text_text_style::default_font_id(self) == Some(0xffff)
            && bytes != source.bytes()
            && self.compact_page_setup().is_some()
            && self.checked_line_layout().is_some()
            && let Some(indexed) =
                rjtd_core::container::index_legacy_compact_jtd(&bytes, max_output_bytes)?
        {
            parse_document(&indexed)?.upgrade_legacy_view(max_output_bytes)?
        } else {
            bytes
        };
        Ok(result)
    }

    // Internal only. Each caller owns the validation of its format-specific
    // fields and checks the projection of the reopened document.
    fn related_streams(&self, streams: &[(String, Vec<u8>)], limit: usize) -> Result<Vec<u8>> {
        let source = self.writable_source()?;
        let Some(bytes) = self.rewrite_related(source, streams, limit)? else {
            return Ok(self.source_containers()[0].bytes().to_vec());
        };
        self.rewrap(source, bytes, limit)
    }

    fn rewrite_related(
        &self,
        source: &SourceContainer,
        streams: &[(String, Vec<u8>)],
        limit: usize,
    ) -> Result<Option<Vec<u8>>> {
        check_size(source.bytes(), limit)?;
        check_size(self.source_containers()[0].bytes(), limit)?;
        let entries = source.directory_entries()?;
        if stream_id(&entries, COMPRESSED_DOCUMENT_PATH)?.is_some()
            || stream_id(&entries, DOCUMENT_TEXT_PATH)?.is_none()
        {
            return Err(Error::Unsupported("missing or ambiguous primary document"));
        }
        let mut old = Vec::new();
        let mut added = Vec::new();
        for (name, data) in streams {
            check_size(data, limit)?;
            if let Some(id) = stream_id(&entries, name)? {
                let before = read(source, id, limit)?;
                if before != *data {
                    old.push((id, before, data));
                }
            } else {
                added.push((name.as_str(), data.as_slice()));
            }
        }
        if old.is_empty() && added.is_empty() {
            return Ok(None);
        }
        let changes = old
            .iter()
            .map(|(id, before, after)| CfbStreamReplacement {
                directory_id: *id,
                expected: before,
                replacement: after,
            })
            .collect::<Vec<_>>();
        rewrite_jtd_with_additions(source.bytes(), &changes, &added, limit).map(Some)
    }
}
