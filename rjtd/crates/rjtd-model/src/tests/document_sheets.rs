use rjtd_core::{Error, ParseLimits};

use super::support::cfb_with_streams;
use crate::parse_document;

const ITEM_INFO: &str = "/ObjectSheets/DocSheet/DocItemInfo";
const FIRST_SHEET: &str = "/ObjectSheets/DocSheet/DOCS_0002/DocumentText";
const SECOND_SHEET: &str = "/ObjectSheets/DocSheet/DOCS_0020/DocumentText";

fn named_text(text: &str) -> Vec<u8> {
    let mut data = vec![0; 32];
    data[..8].copy_from_slice(b"SsmgV.01");
    data[20..28].copy_from_slice(b"TextV.01");
    data[28..32].copy_from_slice(&(text.encode_utf16().count() as u32).to_be_bytes());
    data.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    data
}

fn items(records: &[(u32, &str)]) -> Vec<u8> {
    let mut data = (records.len() as u32).to_le_bytes().to_vec();
    for (id, name) in records {
        data.extend([0x01, 0x02, 0x03, 0x04]);
        data.extend((name.encode_utf16().count() as u32).to_le_bytes());
        data.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        data.extend(id.to_le_bytes());
        data.extend([0x7f; 26]);
    }
    data
}

#[test]
fn associates_sheet_name_candidates_by_id_and_reads_each_body_in_its_own_storage() {
    let root = named_text("Root");
    let first = named_text("First 𠮷");
    let second = named_text("Second");
    let names = items(&[(20, "二"), (2, "一𠮷")]);
    let data = cfb_with_streams(&[
        ("/DocumentText", &root),
        (SECOND_SHEET, &second),
        (FIRST_SHEET, &first),
        (ITEM_INFO, &names),
        ("/ObjectSheets/SheetInfo", b"unknown root name"),
        ("/ObjectSheets/DocSheet/DocItemInfo2", b"unknown path data"),
        ("/ObjectSheets/DocSheet/DOCS_0002/Box/DocumentText", &root),
    ]);

    let document = parse_document(&data).unwrap();
    let inventory = document.document_sheets().unwrap();
    assert_eq!(inventory.sheets.len(), 3);
    assert_eq!(inventory.metadata_streams.len(), 3);
    for (sheet, (path, id, name, text)) in inventory.sheets.iter().zip([
        ("/DocumentText", None, None, "Root"),
        (FIRST_SHEET, Some(2), Some("一𠮷"), "First 𠮷"),
        (SECOND_SHEET, Some(20), Some("二"), "Second"),
    ]) {
        assert_eq!(sheet.body().path(), Some(path));
        assert_eq!(sheet.storage_id_candidate(), id);
        assert_eq!(sheet.name_candidate(), name);
        assert_eq!(sheet.plain_text().unwrap(), text);
    }
    assert_eq!(document.source_containers()[0].bytes(), &data);
}

#[test]
fn reports_root_metadata_without_using_it_as_nested_name_evidence() {
    let body = named_text("Body");
    let root_metadata = items(&[(2, "unverified")]);
    let data = cfb_with_streams(&[
        ("/DocumentText", &body),
        ("/DocItemInfo", &root_metadata),
        (FIRST_SHEET, &body),
    ]);
    let document = parse_document(&data).unwrap();
    let inventory = document.document_sheets().unwrap();

    assert_eq!(inventory.metadata_streams[0].path, "/DocItemInfo");
    assert_eq!(inventory.sheets[1].name_candidate(), None);
    assert_eq!(inventory.sheets[1].plain_text().unwrap(), "Body");
}

#[test]
fn rejects_incomplete_or_ambiguous_name_records_in_the_sheet_query() {
    let body = named_text("Body");
    let mut truncated = items(&[(2, "A")]);
    truncated.pop();
    let duplicate = items(&[(2, "A"), (2, "B")]);
    let mut impossible_count = items(&[(2, "A")]);
    impossible_count[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    for names in [truncated, duplicate, impossible_count] {
        let data = cfb_with_streams(&[
            ("/DocumentText", &body),
            (ITEM_INFO, &names),
            (FIRST_SHEET, &body),
        ]);
        let document = parse_document(&data).unwrap();
        assert!(matches!(
            document.document_sheets(),
            Err(Error::InvalidData(_))
        ));
    }
}

#[test]
fn refuses_a_truncated_body_and_honors_the_explicit_read_budget() {
    let root = named_text("Root");
    let mut incomplete = named_text("Second");
    incomplete.pop();
    let data = cfb_with_streams(&[("/DocumentText", &root), (FIRST_SHEET, &incomplete)]);
    let document = parse_document(&data).unwrap();

    let inventory = document.document_sheets().unwrap();
    assert!(matches!(
        inventory.sheets[1].plain_text(),
        Err(Error::InvalidData(_))
    ));
    let limits = ParseLimits::DEFAULT.with_max_stream_bytes(root.len() - 1);
    let inventory = document.document_sheets_with_limits(limits).unwrap();
    assert!(matches!(
        inventory.sheets[0].plain_text(),
        Err(Error::ResourceLimit { .. })
    ));
}
