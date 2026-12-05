//! Experimental fixed-size source patches; independent of fallback model edits.
use crate::{Document, DocumentTextFlowKind, SourceContainerOrigin, TextSourceSpan};
use rjtd_core::container::{
    CfbDirectoryEntryKind, CfbStreamPatch, patch_cfb_stream_by_id_with_limit,
};
use rjtd_core::{Error, Result};

/// A patch of the original source, not a serialization of the current app state.
/// Native Ichitaro reopen/relayout acceptance is not established by preparing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedSourceTextReplacement {
    patch: CfbStreamPatch,
    source_span: TextSourceSpan,
}

impl PreparedSourceTextReplacement {
    pub fn bytes(&self) -> &[u8] {
        self.patch.bytes()
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.patch.into_bytes()
    }
    pub fn source_span(&self) -> &TextSourceSpan {
        &self.source_span
    }
    pub fn patched_ranges(&self) -> &[std::ops::Range<usize>] {
        self.patch.patched_ranges()
    }
}

impl Document {
    /// Prepares an experimental equal-length ASCII alphanumeric substitution in
    /// one original plain-text event of an uncompressed `/DocumentText` stream.
    ///
    /// This intentionally does not serialize fallback body edits, refresh saved
    /// layout/caches, support fields/inline controls, change lengths, or recompress
    /// JTTC. The caller supplies exact original bytes via `expected` and a source
    /// span (not paragraph/display coordinates). Native reopen remains unverified.
    /// `max_output_bytes` limits the output allocation, not CFB inspection overhead.
    pub fn prepare_original_ascii_replacement(
        &self,
        span: &TextSourceSpan,
        expected: &str,
        replacement: &str,
        max_output_bytes: usize,
    ) -> Result<PreparedSourceTextReplacement> {
        if expected.is_empty()
            || expected.len() != replacement.len()
            || !expected.bytes().all(|b| b.is_ascii_alphanumeric())
            || !replacement.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return Err(Error::Unsupported(
                "source replacement outside equal-length ASCII alphanumerics",
            ));
        }
        if span.unit_start().checked_mul(2) != Some(span.byte_start())
            || span.unit_end().checked_mul(2) != Some(span.byte_end())
            || span.unit_end().checked_sub(span.unit_start()) != Some(expected.len())
        {
            return Err(Error::InvalidData(
                "source replacement span is inconsistent".into(),
            ));
        }
        let source = match self.source_containers() {
            [source] if source.origin() == &SourceContainerOrigin::Input => source,
            _ => {
                return Err(Error::Unsupported(
                    "source replacement without one uncompressed original",
                ));
            }
        };
        if source.bytes().len() > max_output_bytes {
            return Err(Error::ResourceLimit {
                resource: "CFB patch output bytes",
                limit: max_output_bytes,
                actual: source.bytes().len(),
            });
        }
        let flow = self
            .document_text_flow()
            .filter(|flow| flow.source() == "/DocumentText")
            .ok_or(Error::Unsupported(
                "source replacement without direct DocumentText flow",
            ))?;
        let event = flow
            .events()
            .iter()
            .find(|event| {
                event.kind() == DocumentTextFlowKind::Text
                    && event.unit_start() <= span.unit_start()
                    && event.unit_end() >= span.unit_end()
            })
            .ok_or(Error::Unsupported(
                "source replacement outside a single plain text event",
            ))?;
        if !event
            .text()
            .encode_utf16()
            .skip(span.unit_start() - event.unit_start())
            .take(expected.len())
            .eq(expected.encode_utf16())
        {
            return Err(Error::InvalidData(
                "source replacement expected text does not match original flow".into(),
            ));
        }
        let entries = source.directory_entries()?;
        if entries.iter().any(|e| e.path() == Some("/JSCompDocument")) {
            return Err(Error::Unsupported(
                "source replacement in a compressed wrapper",
            ));
        }
        let targets = entries
            .iter()
            .filter(|e| {
                e.kind() == CfbDirectoryEntryKind::Stream && e.path() == Some("/DocumentText")
            })
            .collect::<Vec<_>>();
        let [target] = targets.as_slice() else {
            return Err(Error::Unsupported(
                "source replacement with ambiguous DocumentText identity",
            ));
        };
        let encode = |text: &str| {
            text.encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect::<Vec<_>>()
        };
        let patch = patch_cfb_stream_by_id_with_limit(
            source.bytes(),
            target.id(),
            span.byte_start(),
            &encode(expected),
            &encode(replacement),
            max_output_bytes,
        )?;
        Ok(PreparedSourceTextReplacement {
            patch,
            source_span: span.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::support::cfb_with_streams;
    use crate::{Block, Inline, parse_document};
    use rjtd_core::container::{inspect_cfb_directory, read_cfb_stream};

    fn fixture() -> Vec<u8> {
        fixture_with_text("ALPHA")
    }

    fn fixture_with_text(body: &str) -> Vec<u8> {
        let mut text = vec![0; 32];
        text[..8].copy_from_slice(b"SsmgV.01");
        text[20..28].copy_from_slice(b"TextV.01");
        text[28..32].copy_from_slice(&(1 + body.encode_utf16().count() as u32).to_be_bytes());
        text.extend_from_slice(&[0, 0x1f]);
        text.extend(body.encode_utf16().flat_map(u16::to_be_bytes));
        text.extend_from_slice(&[0, 0x1f, 0, b'Z']); // Preserved undeclared tail.
        cfb_with_streams(&[
            ("/DocumentText", &text),
            ("/Unknown/Nested", b"opaque original"),
        ])
    }

    #[test]
    fn prepares_fixed_size_source_text_and_reparses_without_touching_unknown_bytes() {
        let bytes = fixture();
        let document = parse_document(&bytes).unwrap();
        let span = TextSourceSpan::new(34, 44, 17, 22);
        let patch = document
            .prepare_original_ascii_replacement(&span, "ALPHA", "BRAVO", bytes.len())
            .unwrap();
        let reparsed = parse_document(patch.bytes()).unwrap();
        let Block::Paragraph(paragraph) = &reparsed.blocks()[0] else {
            panic!("paragraph");
        };
        let Inline::Text(run) = &paragraph.inlines()[0] else {
            panic!("text");
        };
        assert_eq!(run.text(), "BRAVO");
        assert_eq!(patch.source_span(), &span);
        assert_eq!(document.source_containers()[0].bytes(), bytes);
        assert_eq!(
            inspect_cfb_directory(patch.bytes()).unwrap(),
            inspect_cfb_directory(&bytes).unwrap()
        );
        assert_eq!(
            read_cfb_stream(patch.bytes(), "/Unknown/Nested").unwrap(),
            b"opaque original"
        );
        for (index, (old, new)) in bytes.iter().zip(patch.bytes()).enumerate() {
            if !patch.patched_ranges().iter().any(|r| r.contains(&index)) {
                assert_eq!(old, new);
            }
        }
        let old = read_cfb_stream(&bytes, "/DocumentText").unwrap();
        let new = read_cfb_stream(patch.bytes(), "/DocumentText").unwrap();
        assert_eq!(&old[..34], &new[..34]);
        assert_eq!(&old[44..], &new[44..]);
    }

    #[test]
    fn rejects_stale_structural_unicode_length_changing_and_invalid_span_edits() {
        let bytes = fixture();
        let document = parse_document(&bytes).unwrap();
        let span = TextSourceSpan::new(34, 44, 17, 22);
        for (expected, replacement) in [
            ("WRONG", "BRAVO"),
            ("ALPHA", "LONGER"),
            ("ALPHA", "A BCD"),
            ("ALPHA", "A\nBCD"),
            ("ALPHA", "😀ABC"),
            ("", ""),
        ] {
            assert!(
                document
                    .prepare_original_ascii_replacement(&span, expected, replacement, bytes.len())
                    .is_err()
            );
        }
        for span in [
            TextSourceSpan::new(34, 44, 0, 5),
            TextSourceSpan::new(35, 45, 17, 22),
            TextSourceSpan::new(32, 42, 16, 21),
            TextSourceSpan::new(44, 54, 22, 27),
            TextSourceSpan::new(usize::MAX, 0, usize::MAX, 0),
        ] {
            assert!(
                document
                    .prepare_original_ascii_replacement(&span, "ALPHA", "BRAVO", bytes.len())
                    .is_err()
            );
        }
        assert!(
            document
                .prepare_original_ascii_replacement(&span, "ALPHA", "BRAVO", bytes.len() - 1)
                .is_err()
        );
        assert!(
            Document::from_plain_text("ALPHA")
                .prepare_original_ascii_replacement(&span, "ALPHA", "BRAVO", bytes.len())
                .is_err()
        );
    }

    #[test]
    fn patches_regular_text_streams_and_ascii_ranges_after_surrogate_pairs() {
        for (text, start, expected_text) in [
            (
                format!("ALPHA{}", "X".repeat(3000)),
                17,
                format!("BRAVO{}", "X".repeat(3000)),
            ),
            ("😀ALPHA".into(), 19, "😀BRAVO".into()),
        ] {
            let bytes = fixture_with_text(&text);
            let document = parse_document(&bytes).unwrap();
            let span = TextSourceSpan::new(start * 2, (start + 5) * 2, start, start + 5);
            let patch = document
                .prepare_original_ascii_replacement(&span, "ALPHA", "BRAVO", bytes.len())
                .unwrap();
            let reparsed = parse_document(patch.bytes()).unwrap();
            let actual = reparsed
                .document_text_flow()
                .unwrap()
                .events()
                .iter()
                .map(|event| event.text())
                .collect::<String>();
            assert_eq!(actual, expected_text);
        }
    }
}
