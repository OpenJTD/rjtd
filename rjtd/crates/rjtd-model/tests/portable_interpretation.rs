//! Synthetic interpretation contracts; these fixtures are not native JTD evidence.
use std::io::{Cursor, Write};

use rjtd_core::document_text::{DocumentTextMapKind, extract_document_text, map_document_text};
use rjtd_model::{DocumentTextFlowKind, parse_document};

const MARKER: &[u8] = include_bytes!("fixtures/interpretation/marker-unicode.bin");
const NAMED: &[u8] = include_bytes!("fixtures/interpretation/named-style-tail.bin");

#[test]
fn reads_portable_unicode_text_and_utf16_source_ranges() {
    let expected = "始点 A😀B\n終点";
    assert_eq!(extract_document_text(MARKER), expected);
    let map = map_document_text(MARKER);
    assert!(map.content_span().is_none());
    assert_eq!(map.entries().len(), 1);
    let entry = &map.entries()[0];
    assert_eq!(entry.kind(), DocumentTextMapKind::TextRun);
    assert_eq!(entry.text(), expected);
    assert_eq!((entry.byte_start(), entry.byte_end()), (10, 30));
    assert_eq!((entry.unit_start(), entry.unit_end()), (5, 15));
}

#[test]
fn excludes_portable_style_tail_from_declared_content() {
    // A second marker followed by B is outside the declared content.
    assert_eq!(&NAMED[36..], &[0, 0x1f, 0, b'B']);
    assert_eq!(extract_document_text(NAMED), "A");
    let map = map_document_text(NAMED);
    let span = map.content_span().unwrap();
    assert_eq!((span.unit_start(), span.unit_end()), (16, 18));
    assert_eq!(map.entries().len(), 1);
    let entry = &map.entries()[0];
    assert_eq!(entry.text(), "A");
    assert_eq!((entry.byte_start(), entry.byte_end()), (34, 36));
    assert_eq!((entry.unit_start(), entry.unit_end()), (17, 18));
}

#[test]
fn preserves_portable_source_flow_and_unknown_auxiliary_bytes() {
    let unknown = [0xff, 0, 0x55];
    let mut compound = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for (name, bytes) in [("/DocumentText", NAMED), ("/Footnote", &unknown[..])] {
        compound
            .create_stream(name)
            .unwrap()
            .write_all(bytes)
            .unwrap();
    }
    let bytes = compound.into_inner().into_inner();
    let document = parse_document(&bytes).unwrap();
    for (name, expected) in [("/DocumentText", NAMED), ("/Footnote", &unknown[..])] {
        let stream = document
            .raw_streams()
            .iter()
            .find(|s| s.name() == name)
            .unwrap();
        assert_eq!(stream.bytes(), expected);
    }
    let flow = document.document_text_flow().unwrap();
    assert_eq!(flow.source(), "/DocumentText");
    assert_eq!(
        (
            flow.source_span().byte_start(),
            flow.source_span().byte_end()
        ),
        (32, 36)
    );
    let text = flow
        .events()
        .iter()
        .find(|e| e.kind() == DocumentTextFlowKind::Text)
        .unwrap();
    assert_eq!(text.text(), "A");
    assert_eq!(
        (
            text.source_span().byte_start(),
            text.source_span().byte_end()
        ),
        (34, 36)
    );
    let original = document.clone();
    assert!(document.page_size_mm100_candidate().is_none());
    assert!(document.page_margins_mm100_candidate().is_none());
    assert!(document.bookmark_name_candidates().is_empty());
    assert!(document.footnote_text_candidates().is_empty());
    assert_eq!(document, original);
}
