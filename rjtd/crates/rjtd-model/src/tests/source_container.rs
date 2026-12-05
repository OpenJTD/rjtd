use super::support::cfb_with_streams;
use crate::{Document, SourceContainerOrigin, parse_document, parse_document_with_limits};
use rjtd_core::container::CfbDirectoryEntryKind;
use rjtd_core::{Error, ParseLimits};

fn fixture() -> Vec<u8> {
    cfb_with_streams(&[
        (
            "/DocumentText",
            include_bytes!("../../tests/fixtures/interpretation/named-style-tail.bin"),
        ),
        ("/Uninterpreted/Mini", &[0xff, 0, 0x55, 0x80]),
        ("/Uninterpreted/Regular", &[0x5a; 5001]),
        ("/Uninterpreted/Empty", &[]),
    ])
}

#[test]
fn preserves_all_original_container_bytes_and_uninterpreted_streams() {
    let mut bytes = fixture();
    let mut compound = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    compound.create_storage("/EmptyStorage").unwrap();
    bytes = compound.into_inner().into_inner();
    // Original bytes also cover metadata not projected by the directory diagnostics,
    // unused sectors and any bytes beyond the CFB sector region.
    bytes.extend(b"uninterpreted trailing bytes");
    let document = parse_document(&bytes).unwrap();
    assert_eq!(document.source_containers().len(), 1);
    let source = &document.source_containers()[0];
    assert_eq!(source.origin(), &SourceContainerOrigin::Input);
    assert_eq!(source.bytes(), bytes);
    assert!(
        !document
            .raw_streams()
            .iter()
            .any(|s| s.name().starts_with("/Uninterpreted"))
    );
    let entries = source.directory_entries().unwrap();
    assert!(
        entries.iter().any(
            |e| e.path() == Some("/EmptyStorage") && e.kind() == CfbDirectoryEntryKind::Storage
        )
    );
    for (path, expected) in [
        ("/Uninterpreted/Mini", vec![0xff, 0, 0x55, 0x80]),
        ("/Uninterpreted/Regular", vec![0x5a; 5001]),
        ("/Uninterpreted/Empty", vec![]),
    ] {
        let entry = entries.iter().find(|e| e.path() == Some(path)).unwrap();
        let snapshot = source
            .read_stream_with_limit(entry.id(), expected.len())
            .unwrap();
        assert_eq!(snapshot.bytes(), expected);
        assert!(snapshot.is_complete());
    }
    let cloned = document.clone();
    assert!(std::ptr::eq(
        source.bytes().as_ptr(),
        cloned.source_containers()[0].bytes().as_ptr()
    ));
    assert_eq!(document, cloned);
    assert!(!format!("{source:?}").contains("uninterpreted trailing bytes"));
    assert!(
        Document::from_plain_text("new document")
            .source_containers()
            .is_empty()
    );
}

#[test]
fn bounds_original_retention_with_the_existing_input_and_stream_limits() {
    let bytes = fixture();
    let limits = ParseLimits::DEFAULT.with_max_input_bytes(bytes.len());
    assert_eq!(
        parse_document_with_limits(&bytes, limits)
            .unwrap()
            .source_containers()[0]
            .bytes(),
        bytes
    );
    assert!(matches!(
        parse_document_with_limits(&bytes, limits.with_max_input_bytes(bytes.len() - 1)),
        Err(Error::ResourceLimit {
            resource: "input bytes",
            ..
        })
    ));
    assert!(matches!(
        parse_document_with_limits(&bytes, limits.with_max_streams(3)),
        Err(Error::ResourceLimit {
            resource: "document streams",
            ..
        })
    ));
}

#[test]
fn propagates_directory_path_growth_limits_before_model_inspection() {
    let mut compound = cfb::CompoundFile::open(std::io::Cursor::new(fixture())).unwrap();
    let mut path = String::new();
    for _ in 0..400 {
        path.push_str("/RepeatedStorage");
        compound.create_storage(&path).unwrap();
    }
    let bytes = compound.into_inner().into_inner();
    assert!(matches!(
        parse_document(&bytes),
        Err(Error::ResourceLimit {
            resource: "CFB directory path bytes",
            ..
        })
    ));
}

#[test]
#[cfg(feature = "rendering")]
fn preserves_original_archive_through_body_edits_and_snapshot_restore() {
    let bytes = fixture();
    let document = parse_document(&bytes).unwrap();
    let shared_source = document.source_containers()[0].clone();
    let mut core = crate::DocumentCore::from_document(document);
    let original_text = core.get_text_range(0, 0, 0, 100).unwrap();
    let snapshot = core.save_snapshot();
    core.insert_text(0, 0, 0, "edited ").unwrap();
    assert_ne!(core.get_text_range(0, 0, 0, 100).unwrap(), original_text);
    assert_eq!(core.document.source_containers()[0].bytes(), bytes);
    assert!(std::ptr::eq(
        core.document.source_containers()[0].bytes().as_ptr(),
        shared_source.bytes().as_ptr()
    ));
    core.restore_snapshot(snapshot).unwrap();
    assert_eq!(core.get_text_range(0, 0, 0, 100).unwrap(), original_text);
    assert!(std::ptr::eq(
        core.document.source_containers()[0].bytes().as_ptr(),
        shared_source.bytes().as_ptr()
    ));
}
