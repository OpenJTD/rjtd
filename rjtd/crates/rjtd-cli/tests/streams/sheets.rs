use std::fs;
use std::io::{Cursor, Write};
use std::process::Command;

use super::support::write_sample;

#[test]
fn sheet_only_documents_with_multiple_bodies_require_an_explicit_choice() {
    let mut cfb = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for (id, text) in [(2, "乙"), (1, "甲")] {
        let dir = format!("/ObjectSheets/DocSheet/DOCS_{id:04}");
        cfb.create_storage_all(&dir).unwrap();
        let mut body = vec![0; 32];
        body[..8].copy_from_slice(b"SsmgV.01");
        body[20..28].copy_from_slice(b"TextV.01");
        body[28..32].copy_from_slice(&1u32.to_be_bytes());
        body.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        cfb.create_stream(format!("{dir}/DocumentText"))
            .unwrap()
            .write_all(&body)
            .unwrap();
    }
    let path = write_sample(cfb.into_inner().into_inner());
    let cat = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("cat")
        .arg(&path)
        .output()
        .unwrap();
    let selected = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("sheets")
        .arg(&path)
        .args(["--text", "1"])
        .output()
        .unwrap();
    fs::remove_file(path).unwrap();
    assert!(!cat.status.success());
    assert!(cat.stdout.is_empty());
    assert!(String::from_utf8_lossy(&cat.stderr).contains("select a sheet explicitly"));
    assert!(selected.status.success());
    assert_eq!(selected.stdout, "乙".as_bytes());
}

#[test]
fn sheets_lists_bodies_and_extracts_only_the_requested_sheet() {
    let mut cfb = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    let sheet_path = "/ObjectSheets/DocSheet/DOCS_0012/DocumentText";
    cfb.create_storage_all("/ObjectSheets/DocSheet/DOCS_0012")
        .unwrap();
    for (path, text) in [("/DocumentText", "Root"), (sheet_path, "第十二頁")] {
        let mut body = vec![0; 32];
        body[..8].copy_from_slice(b"SsmgV.01");
        body[20..28].copy_from_slice(b"TextV.01");
        body[28..32].copy_from_slice(&(text.encode_utf16().count() as u32).to_be_bytes());
        body.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
        cfb.create_stream(path).unwrap().write_all(&body).unwrap();
    }
    let path = write_sample(cfb.into_inner().into_inner());
    let run = |command: &str, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rjtd"))
            .arg(command)
            .arg(&path)
            .args(args)
            .output()
            .unwrap()
    };

    let list = run("sheets", &[]);
    let selected = run("sheets", &["--text", "1"]);
    let invalid = run("sheets", &["--text", "2"]);
    let cat = run("cat", &[]);
    fs::remove_file(&path).unwrap();

    assert!(list.status.success(), "{:?}", list.stderr);
    let listed = String::from_utf8(list.stdout).unwrap();
    assert!(listed.contains("sheet-candidates\t2"));
    assert!(listed.contains(&format!("storage-id-candidate=12\t{sheet_path}\t-")));
    assert!(selected.status.success(), "{:?}", selected.stderr);
    assert_eq!(selected.stdout, "第十二頁".as_bytes());
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("out of range"));
    assert!(cat.status.success(), "{:?}", cat.stderr);
    assert_eq!(cat.stdout, b"Root");
}
