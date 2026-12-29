use std::fs;
use std::path::PathBuf;
use std::process::Command;

use super::support::*;

#[test]
fn page_layer_tree_command_reports_facing_page_decoration_evidence() {
    let path = a5_page_layer_tree_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("page-layer-tree")
        .arg(&path)
        .arg("5")
        .output()
        .unwrap();

    let parent = path.parent().map(PathBuf::from);
    fs::remove_file(&path).unwrap();
    if let Some(parent) = parent {
        fs::remove_dir(parent).unwrap();
    }

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_json_brackets_balanced(&stdout);
    assert!(stdout.contains("]},\"textSources\""));
    assert!(stdout.contains("\"type\":\"pageDecoration\""));
    assert!(stdout.contains("\"source\":\"autoTextInfo+pageLayoutStylePairedSlots+documentText\""));
    assert!(stdout.contains("\"projectionKind\":\"layoutStyleAutoTextProjection\""));
    assert!(stdout.contains("\"decoded\":false"));
    assert!(stdout.contains("\"sidePolicy\":\"facing-pages-odd-right-even-left\""));
    assert!(stdout.contains("\"sidePolicyDecoded\":false"));
    assert!(stdout.contains("\"facingPagesCandidate\":true"));
    assert!(stdout.contains("\"pairedSlotPairs\":[\"0x32/0x33\"]"));
    assert!(stdout.contains("\"slotEvidence\""));
    assert!(stdout.contains("\"side\":\"left\""));
    assert!(stdout.contains("\"pageNumber\":6"));
    assert!(stdout.contains("\"headerText\":\"一、午后の授業\""));
}

#[test]
fn page_info_command_reports_page_metrics_and_mark_context() {
    let path = tiny_cfb_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("page-info")
        .arg(&path)
        .arg("0")
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_json_brackets_balanced(&stdout);
    assert!(stdout.contains("\"pageIndex\":0"));
    assert!(stdout.contains("\"pageNumber\":1"));
    assert!(stdout.contains("\"columns\":[{\"x\":72.0,\"width\":650.0}]"));
    assert!(stdout.contains("\"layoutMarkEvidence\":null"));
}

#[test]
fn document_info_command_reports_document_view_styles_writing_mode_candidate() {
    let path = document_info_path_with_document_view_styles(0x1001);
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("document-info")
        .arg(&path)
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_json_brackets_balanced(&stdout);
    assert!(stdout.contains("\"writingMode\":\"horizontal\""));
    assert!(stdout.contains(
        "\"writingModeDecision\":{\"selected\":\"horizontal\",\"source\":\"default-horizontal\""
    ));
    assert!(stdout.contains("\"documentViewStylesCandidate\":\"vertical-rl\""));
    assert!(stdout.contains("\"documentViewStylesDisagreesWithSelected\":true"));
    assert!(stdout.contains("\"writingModeCandidateFromDocumentViewStyles\":\"vertical-rl\""));
    assert!(stdout.contains("\"writingModeCandidateFromDocumentViewStylesSourceBacked\":true"));
    assert!(stdout.contains("\"writingModeCandidateFromDocumentViewStylesFirstRecordCode\":4097"));
    assert!(
        stdout.contains(
            "\"writingModeCandidateFromDocumentViewStylesFirstRecordCodeHex\":\"0x1001\""
        )
    );
}

#[test]
fn document_info_command_reports_paper_mark_bit_diagnostics() {
    let path = paper_mark_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("document-info")
        .arg(&path)
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_json_brackets_balanced(&stdout);
    assert!(stdout.contains("\"writingModeCandidateFromPaperMark\":\"vertical-rl\""));
    assert!(stdout.contains("\"writingModeCandidateDecoded\":false"));
    assert!(stdout.contains("\"paperMarkFlagBit0VerticalCandidate\":true"));
    assert!(stdout.contains("\"paperMarkFlagBit17IndexStepCandidate\":false"));
    assert!(stdout.contains(
        "\"paperMarkWritingModeCandidateEvidence\":[\"paper-mark-flag-bit0-vertical-corpus-consistent\"]"
    ));
    assert!(stdout.contains(
        "\"paperMarkWritingModeCandidateBlockers\":[\"paper-mark-writing-mode-flag-semantics-unproven\"]"
    ));
}

#[test]
fn page_svg_command_writes_rendered_svg_page() {
    let path = tiny_cfb_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("page-svg")
        .arg(&path)
        .arg("0")
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.starts_with("<svg "));
    assert!(stdout.contains("class=\"rjtd-text\""));
    assert!(stdout.contains(">銀河</text>"));
}

fn named_text_stream(words: Vec<u16>) -> Vec<u8> {
    let mut bytes = b"SsmgV.01".to_vec();
    bytes.extend([0; 12]);
    bytes.extend(b"TextV.01");
    bytes.extend((words.len() as u32).to_be_bytes());
    bytes.extend(words.into_iter().flat_map(u16::to_be_bytes));
    bytes
}

#[test]
fn text_exports_separate_only_exact_control_table_runs() {
    use std::io::{Cursor, Write};
    for last in ["B2", ""] {
        let mut body = "BEFORE\n".encode_utf16().collect::<Vec<_>>();
        for row in [["A1", "A2"], ["B1", last]] {
            body.extend([
                14, 28, 16, 19, 0, 143, 7, 100, 0, 0, 8, 97, 0, 0, 65535, 0, 19, 0, 16, 31,
            ]);
            for (x, text) in [4, 54].into_iter().zip(row) {
                body.extend([28, 48, 12, 0, x, x + 44, 255, 0, 12, 0, 48, 31]);
                body.extend(text.encode_utf16());
            }
            body.push(14);
        }
        body.push(14);
        body.extend("AFTER\n".encode_utf16());
        let mut cfb = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        cfb.create_stream("/DocumentText")
            .unwrap()
            .write_all(&named_text_stream(body))
            .unwrap();
        let doc = rjtd_model::parse_document(&cfb.into_inner().into_inner()).unwrap();
        assert_eq!(doc.plain_text(), format!("BEFORE\nA1A2B1{last}AFTER\n"));
        let html = rjtd_export::to_html(&doc);
        let md = rjtd_export::to_markdown(&doc);
        if last.is_empty() {
            assert_eq!(md, "BEFORE\n\nA1A2B1AFTER\n\n");
            assert!(html.contains("<p>A1A2B1AFTER</p>"));
        } else {
            assert_eq!(md, "BEFORE\n\nA1 | A2\n\nB1 | B2\n\nAFTER\n\n");
            assert!(html.contains("<p>A1 | A2</p>\n<p>B1 | B2</p>\n<p>AFTER</p>"));
        }
    }
}

fn footnote_sample(offset: u8, content: &str) -> PathBuf {
    use std::io::{Cursor, Write};
    let marker = [0x1c, 1, 7, 0, 0, 1, 0x1d, 42, 49, 0x1e, 5, 0, 1, 0x1f];
    let mut body = vec![42u16, 49];
    body.extend([0x1c, 0, 13, 0, 14, 0, 123, 0x10, 0, 13, 0, 0, 0x1f]);
    body.extend(marker);
    let mut note = vec![0x1c, 0, 13, 0, 15, 0, 123, 0x30, 0, 13, 0, 0, 0x1f];
    note.extend(marker);
    note.extend(content.encode_utf16());
    note.push(13);
    note.extend([0x1c, 0, 13, 0, 15, 0, 123, 0x30, 0xffff, 13, 0, 0, 0x1f]);
    let body = named_text_stream(body);
    let note = named_text_stream(note);
    let link = [
        0, 1, 0, 1, 0, 0, 0, 44, 0, 1, 0, 0, 0, 26, 255, 255, 255, 255, 0, 0, 0, offset, 255, 255,
        255, 255, 1, 0, 255, 255, 255, 255, 0, 1, 0, 0, 0, 0, 255, 255, 255, 255, 0, 0,
    ];
    let mut cfb = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for (name, bytes) in [
        ("/DocumentText", body.as_slice()),
        ("/Footnote", &note),
        ("/FootnoteLink", &link),
    ] {
        cfb.create_stream(name).unwrap().write_all(bytes).unwrap();
    }
    write_sample(cfb.into_inner().into_inner())
}

#[test]
fn html_links_only_the_source_bound_note_and_escapes_its_text() {
    for offset in [2u8, 3] {
        let path = footnote_sample(offset, "<注>&");
        let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
            .arg("export")
            .arg(&path)
            .args(["--format", "html"])
            .output()
            .unwrap();
        fs::remove_file(path).unwrap();
        assert!(output.status.success());
        let html = String::from_utf8(output.stdout).unwrap();
        assert!(!html.contains("<注>"));
        if offset == 2 {
            assert!(html.contains("<p>*1<a role=\"doc-noteref\" href=\"#rjtd-note\">*1</a></p>"));
            assert_eq!(html.matches("*1 &lt;注&gt;&amp;</aside>").count(), 1);
        } else {
            assert!(!html.contains("doc-noteref") && !html.contains("<aside"));
        }
    }
}

#[test]
fn markdown_keeps_only_the_linked_footnote_as_literal_text() {
    for offset in [2, 3] {
        let path = footnote_sample(offset, "**重要** <A> &copy;\r[A-1]: 表1");
        let export = |format| {
            let out = Command::new(env!("CARGO_BIN_EXE_rjtd"))
                .arg("export")
                .arg(&path)
                .args(["--format", format])
                .output()
                .unwrap();
            assert!(out.status.success() && out.stderr.is_empty());
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(export("text"), "*1*1\n");
        let expected = if offset == 2 {
            "\\*1\\*1\n\n\\*1 \\*\\*重要\\*\\* \\<A> \\&copy;\n\\[A-1]: 表1\n\n"
        } else {
            "\\*1\\*1\n\n"
        };
        assert_eq!(export("md"), expected);
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn pdf_only_warns_for_a_linked_footnote_omitted_from_the_page() {
    for (offset, width, omitted) in [
        (2, 10, false),
        (2, 60, false),
        (2, 4000, true),
        (3, 60, false),
    ] {
        let path = footnote_sample(offset, &"W".repeat(width));
        let pdf = path.with_extension("pdf");
        let out = Command::new(env!("CARGO_BIN_EXE_rjtd"))
            .arg("export")
            .arg(&path)
            .args(["--format", "pdf", "-o"])
            .arg(&pdf)
            .output()
            .unwrap();
        fs::remove_file(path).unwrap();
        assert!(out.status.success() && out.stdout.is_empty());
        assert!(fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
        fs::remove_file(pdf).unwrap();
        if omitted {
            assert_eq!(
                out.stderr,
                b"warning: linked footnote omitted from PDF, available in Markdown and HTML\n"
            );
        } else {
            assert!(out.stderr.is_empty());
        }
    }
}

#[test]
fn export_command_marks_embedded_document_text_source() {
    let path = embedded_document_text_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("export")
        .arg(&path)
        .arg("--format")
        .arg("json")
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("\"text\":\"Note\""));
    assert!(stdout.contains("\"rawStreams\":[{\"name\":\"/EmbeddedDocumentText\""));
}

#[test]
fn export_command_writes_json_from_document_model() {
    let path = tiny_cfb_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("export")
        .arg(&path)
        .arg("--format")
        .arg("json")
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("\"type\":\"paragraph\""));
    assert!(stdout.contains("\"text\":\"銀河\""));
    assert!(stdout.contains("\"text\":\"鉄道\""));
    assert!(stdout.contains("\"sourceSpan\":{\"byteStart\":10,\"byteEnd\":14"));
    assert!(stdout.contains("\"rawStreams\":[{\"name\":\"/DocumentText\",\"size\":24}]"));
}

#[test]
fn export_command_writes_markdown_from_document_model() {
    let path = tiny_cfb_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("export")
        .arg(&path)
        .arg("--format")
        .arg("md")
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "銀河鉄道\n\n");
}

#[test]
fn export_command_writes_text_from_document_model() {
    let path = tiny_cfb_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("export")
        .arg(&path)
        .arg("--format")
        .arg("text")
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "銀河鉄道\n");
}

#[test]
fn export_command_accepts_txt_alias() {
    let path = tiny_cfb_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("export")
        .arg(&path)
        .arg("--format")
        .arg("txt")
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "銀河鉄道\n");
}

#[test]
fn export_command_writes_html_from_document_model() {
    let path = tiny_cfb_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("export")
        .arg(&path)
        .arg("--format")
        .arg("html")
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("<p>銀河鉄道</p>"));
    assert!(stdout.starts_with("<!DOCTYPE html>"));
}

#[test]
fn export_command_writes_pdf_from_document_model() {
    let path = tiny_cfb_path();
    let output_path = path.with_extension("pdf");
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("export")
        .arg(&path)
        .arg("--format")
        .arg("pdf")
        .arg("-o")
        .arg(&output_path)
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let pdf = fs::read(&output_path).unwrap();
    fs::remove_file(&output_path).unwrap();

    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pdf.ends_with(b"%%EOF"));
}

#[cfg(target_os = "macos")]
#[test]
fn export_command_replaces_quarantined_pdf_output_file() {
    let path = tiny_cfb_path();
    let output_path = path.with_extension("pdf");
    fs::write(&output_path, b"stale pdf").unwrap();
    let xattr_output = Command::new("xattr")
        .arg("-w")
        .arg("com.apple.quarantine")
        .arg("0081;00000000;;")
        .arg(&output_path)
        .output()
        .unwrap();
    assert!(
        xattr_output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&xattr_output.stderr)
    );

    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("export")
        .arg(&path)
        .arg("--format")
        .arg("pdf")
        .arg("-o")
        .arg(&output_path)
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let pdf = fs::read(&output_path).unwrap();
    let quarantine = Command::new("xattr")
        .arg("-p")
        .arg("com.apple.quarantine")
        .arg(&output_path)
        .output()
        .unwrap();
    fs::remove_file(&output_path).unwrap();

    assert!(pdf.starts_with(b"%PDF-"));
    assert!(
        !quarantine.status.success(),
        "quarantine xattr survived PDF output replacement: {}",
        String::from_utf8_lossy(&quarantine.stdout)
    );
}

#[test]
fn export_command_rejects_pdf_without_output_path() {
    let path = tiny_cfb_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("export")
        .arg(&path)
        .arg("--format")
        .arg("pdf")
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("PDF export requires"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn export_command_rejects_unknown_format() {
    let path = tiny_cfb_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("export")
        .arg(&path)
        .arg("--format")
        .arg("docx")
        .output()
        .unwrap();

    fs::remove_file(&path).unwrap();

    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unsupported export format: docx"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn saved_pagination_reports_only_the_decision_for_an_unmarked_document() {
    let path = tiny_cfb_path();
    let output = Command::new(env!("CARGO_BIN_EXE_rjtd"))
        .arg("saved-pagination")
        .arg(&path)
        .output()
        .unwrap();
    fs::remove_file(&path).unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "saved-pagination\tstatus=rejected\treason=source-margins\n"
    );
}
