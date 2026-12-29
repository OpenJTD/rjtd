use super::*;
use rjtd_core::container::{inspect_cfb_directory, read_cfb_stream};
use rjtd_core::document_text::{extract_document_text, read_document_text_stream};

const LIMIT: usize = 8 * 1024 * 1024;
fn text(data: &[u8]) -> String {
    extract_document_text(&read_document_text_stream(data).unwrap())
}

#[test]
fn saves_new_plain_body_and_reuses_the_reopened_bytes() {
    for body in ["", "abc", "あ😀\n\nニヒメ", "끝\n"] {
        let data = Document::create_plain_jtd(body, LIMIT).unwrap();
        let doc = parse_document(&data).unwrap();
        assert_eq!(text(&data), body);
        assert_eq!(doc.save_jtd(LIMIT).unwrap(), data);
        assert!(doc.save_jtd(data.len() - 1).is_err());
        let changed = doc.save_jtd_with_text("新しい 글\n第二段", LIMIT).unwrap();
        assert_eq!(text(&changed), "新しい 글\n第二段");
        assert_eq!(doc.source_containers()[0].bytes(), data);
    }
    let new = Document::from_plain_text("Word\n새 문서");
    assert_eq!(text(&new.save_jtd(LIMIT).unwrap()), "Word\n새 문서");
}

#[test]
fn rejects_non_text_edits_and_stale_or_invalid_targets() {
    let data = Document::create_plain_jtd("abc", LIMIT).unwrap();
    let mut doc = parse_document(&data).unwrap();
    for (start, old, new) in [
        (16, "z", "a"),
        (16, "", "x\u{1c}"),
        (99, "", "X"),
        (0, "", "x"),
    ] {
        assert!(
            doc.prepare_original_text_edits(
                &[DocumentTextEdit {
                    unit_start: start,
                    expected: old,
                    replacement: new
                }],
                LIMIT
            )
            .is_err()
        );
    }
    let Block::Paragraph(p) = &mut doc.blocks[0] else {
        unreachable!()
    };
    p.style = Some(crate::StyleRef::new("changed"));
    assert!(doc.save_jtd(LIMIT).is_err());
}

#[test]
fn keeps_unrelated_storage_when_the_main_stream_changes_size() {
    let source = crate::tests::support::cfb_with_streams(&[
        (
            "/DocumentText",
            &create_document_text("猫\n猫\n猫", LIMIT).unwrap(),
        ),
        ("/Nested/Private", &[67; 8000]),
        ("/Unknown", &[22; 57]),
    ]);
    let doc = parse_document(&source).unwrap();
    let new = format!("{}\n犬\n猫", "😀".repeat(2000));
    let saved = doc.save_jtd_with_text(&new, LIMIT).unwrap();
    assert_eq!(text(&saved), new);
    for name in ["/Nested/Private", "/Unknown"] {
        assert_eq!(
            read_cfb_stream(&source, name).unwrap(),
            read_cfb_stream(&saved, name).unwrap()
        );
    }
    assert_eq!(
        inspect_cfb_directory(&source).unwrap().len(),
        inspect_cfb_directory(&saved).unwrap().len()
    );
    let short = parse_document(&saved)
        .unwrap()
        .save_jtd_with_text("文", LIMIT)
        .unwrap();
    assert_eq!(text(&short), "文");
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn reopens_edited_native_documents_and_preserves_all_other_streams() {
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    for name in [
        "plain-body-font14",
        "character-style-base",
        "character-font-runs",
        "pages-automatic",
        "writing-vertical",
        "writing-horizontal-control",
        "paragraph-indent-base",
    ] {
        let input = std::fs::read(root.join(format!("{name}.jtd"))).unwrap();
        let doc = parse_document(&input).unwrap();
        let old = text(&input);
        for change in [
            "追加😀한글".to_string(),
            "\n追加\n".to_string(),
            "あ".repeat(2300),
        ] {
            let next = format!("{change}{old}");
            let saved = doc
                .save_jtd_with_text(&next, LIMIT)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(text(&saved), next);
            let reopened = parse_document(&saved).unwrap();
            assert_eq!(reopened.save_jtd(LIMIT).unwrap(), saved);
            let restored = reopened
                .save_jtd_with_text(&old, LIMIT)
                .unwrap_or_else(|e| panic!("restore {name}: {e}"));
            assert_eq!(text(&restored), old);
            for entry in inspect_cfb_directory(&input).unwrap() {
                if entry.kind() != CfbDirectoryEntryKind::Stream {
                    continue;
                }
                let path = entry.path().unwrap();
                if !matches!(path, "/DocumentText" | "/LineMark") {
                    assert!(
                        read_cfb_stream(&saved, path).unwrap()
                            == read_cfb_stream(&input, path).unwrap(),
                        "{name} {path}"
                    );
                }
                assert!(
                    read_cfb_stream(&restored, path).unwrap()
                        == read_cfb_stream(&input, path).unwrap(),
                    "restore {name} {path}"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn rewrites_a_native_lh5_template_with_its_outer_streams_intact() {
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    let original = std::fs::read(root.join("template-jttc.jttc")).unwrap();
    let doc = parse_document(&original).unwrap();
    let next = text(&original).replacen("MARK-A", "마크 日本語😀", 1);
    assert_ne!(text(&original), next);
    let saved = doc.save_jtd_with_text(&next, LIMIT).unwrap();
    let reopened = parse_document(&saved).unwrap();
    assert_eq!(reopened.source_containers().len(), 2);
    assert_eq!(text(&saved), next);
    let restored = reopened
        .save_jtd_with_text(&text(&original), LIMIT)
        .unwrap();
    assert_eq!(text(&restored), text(&original));
    for e in inspect_cfb_directory(&original).unwrap() {
        if e.kind() != CfbDirectoryEntryKind::Stream || e.path() == Some(COMPRESSED_DOCUMENT_PATH) {
            continue;
        }
        let path = e.path().unwrap();
        assert!(
            read_cfb_stream(&original, path).unwrap() == read_cfb_stream(&saved, path).unwrap()
        );
    }
}

#[cfg(feature = "rendering")]
#[test]
fn saves_paragraph_edits_including_leading_and_trailing_breaks_and_undo() {
    use crate::DocumentCore;
    let data = Document::create_plain_jtd("あいう\nかき", LIMIT).unwrap();
    let mut core = DocumentCore::from_bytes(&data).unwrap();
    let snapshot = core.save_snapshot();
    core.insert_text(0, 0, 1, "😀").unwrap();
    core.delete_text(0, 1, 0, 1).unwrap();
    core.split_paragraph(0, 1, 1).unwrap();
    core.split_paragraph(0, 0, 0).unwrap();
    let saved = core.save_jtd(LIMIT).unwrap();
    assert_eq!(text(&saved), "\nあ😀いう\nき\n");
    let mut again = DocumentCore::from_bytes(&saved).unwrap();
    assert_eq!(again.get_paragraph_count(0).unwrap(), 4);
    again.insert_text(0, 3, 0, "山").unwrap();
    again.merge_paragraph(0, 2).unwrap();
    assert_eq!(text(&again.save_jtd(LIMIT).unwrap()), "\nあ😀いうき\n山");
    core.restore_snapshot(snapshot).unwrap();
    assert_eq!(core.save_jtd(LIMIT).unwrap(), data);
    core.set_writing_mode(crate::WritingMode::VerticalRl);
    assert!(core.save_jtd(LIMIT).is_err());
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn changes_existing_ruby_and_table_text_without_editing_their_frames() {
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    let raw = std::fs::read(root.join("ruby-footnote.jtd")).unwrap();
    let doc = parse_document(&raw).unwrap();
    let changed = doc
        .prepare_original_text_edits(
            &[
                DocumentTextEdit {
                    unit_start: 35,
                    expected: "日本語",
                    replacement: "漢字",
                },
                DocumentTextEdit {
                    unit_start: 50,
                    expected: "にほんご",
                    replacement: "かんじ",
                },
            ],
            LIMIT,
        )
        .unwrap();
    let ruby = parse_document(&changed).unwrap();
    let Block::Paragraph(p) = &ruby.blocks()[0] else {
        unreachable!()
    };
    assert!(p.inlines().iter().any(
        |i| matches!(i,Inline::Ruby(r) if r.base_text()=="漢字" && r.annotation_text()=="かんじ")
    ));
    assert!(
        doc.prepare_original_text_edits(
            &[DocumentTextEdit {
                unit_start: 97,
                expected: "*1",
                replacement: "*1234"
            },],
            LIMIT
        )
        .is_err()
    );
    let table = std::fs::read(root.join("table-1x3.jtd")).unwrap();
    let doc = parse_document(&table).unwrap();
    let changed = doc
        .prepare_original_text_edits(
            &[DocumentTextEdit {
                unit_start: 120,
                expected: "R01C01",
                replacement: "一列目",
            }],
            LIMIT,
        )
        .unwrap();
    assert_eq!(text(&changed), text(&table).replace("R01C01", "一列目"));
    let next = parse_document(&changed).unwrap();
    assert_eq!(doc.table_candidates().len(), next.table_candidates().len());
}

#[test]
fn persists_face_color_and_size_inside_a_literal_and_restores_its_neighbors() {
    use rjtd_core::document_text::{DocumentTextStyleResolver, DocumentTextStyleTypedValue::*};
    let mut data = Document::create_plain_jtd("字ABC字", LIMIT).unwrap();
    for style in [
        JtdCharacterStyle::Bold,
        JtdCharacterStyle::ColorRgb([10, 20, 30]),
        JtdCharacterStyle::FontSizeMm100(494),
    ] {
        let doc = parse_document(&data).unwrap();
        data = doc
            .prepare_original_character_style(17, "ABC", style, LIMIT)
            .unwrap();
    }
    let stream = read_document_text_stream(&data).unwrap();
    let style = DocumentTextStyleResolver::from_document_text_bytes(&stream);
    assert_eq!(
        style.uniform_value_in_range(17, 20, 20),
        Some(U32(0x84000000))
    );
    assert_eq!(
        style.uniform_value_in_range(17, 20, 15),
        Some(U32(0x001e140a))
    );
    assert_eq!(style.uniform_value_in_range(17, 20, 2), Some(U16(494)));
    assert_eq!(style.uniform_value_in_range(20, 21, 2), Some(U16(0)));
    assert_eq!(style.uniform_value_in_range(16, 17, 15), None);
    assert_eq!(text(&data), "字ABC字");
    let doc = parse_document(&data).unwrap();
    assert!(
        doc.prepare_original_character_style(17, "ABC", JtdCharacterStyle::FontId(1), LIMIT)
            .is_err()
    );
    assert!(
        doc.prepare_original_character_style(17, "xyz", JtdCharacterStyle::Bold, LIMIT)
            .is_err()
    );
    let saved = doc.save_jtd_with_text("字A漢字BC字", LIMIT).unwrap();
    let updated = DocumentTextStyleResolver::from_document_text_bytes(
        &read_document_text_stream(&saved).unwrap(),
    );
    assert_eq!(
        updated.uniform_value_in_range(17, 22, 20),
        Some(U32(0x84000000))
    );
    assert_eq!(
        updated.uniform_value_in_range(22, 23, 20),
        Some(U32(0x80000000))
    );
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn replaces_native_character_styles_and_preserves_font_identity() {
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    let input = std::fs::read(root.join("character-style-runs.jtd")).unwrap();
    let doc = parse_document(&input).unwrap();
    let revised = doc
        .prepare_original_character_style(23, "BOLD", JtdCharacterStyle::Italic, LIMIT)
        .unwrap();
    let after = parse_document(&revised).unwrap();
    assert_eq!(after.plain_text(), doc.plain_text());
    assert_eq!(after.fonts(), doc.fonts());
    let input = std::fs::read(root.join("character-font-runs.jtd")).unwrap();
    let doc = parse_document(&input).unwrap();
    let id = doc
        .fonts()
        .iter()
        .find(|f| f.id() != 1 && !f.name().is_empty())
        .unwrap()
        .id();
    let first = text(&input).chars().next().unwrap().to_string();
    let revised = doc
        .prepare_original_character_style(16, &first, JtdCharacterStyle::FontId(id), LIMIT)
        .unwrap();
    let after = parse_document(&revised).unwrap();
    let span = crate::TextSourceSpan::new(32, 34, 16, 17);
    assert_eq!(
        after
            .text_character_style_source_candidate(&span)
            .unwrap()
            .font()
            .unwrap()
            .0,
        id
    );
}

#[test]
fn resizing_the_only_stream_does_not_leave_its_old_payload_in_free_sectors() {
    let token = "REPLACED-ORIGINAL-文字";
    let encoded: Vec<_> = token.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let large = token.repeat(200);
    // Exercise a single-stream container explicitly. New documents also
    // have a segment index, so their mini sectors may be noncontiguous.
    let mut bytes = crate::tests::support::cfb_with_streams(&[(
        "/DocumentText",
        &create_document_text("短文", LIMIT).unwrap(),
    )]);
    for wanted in [large.as_str(), "", token, &large, "短文"] {
        bytes = parse_document(&bytes)
            .unwrap()
            .save_jtd_with_text(wanted, LIMIT)
            .unwrap();
        assert_eq!(text(&bytes), wanted);
        assert_eq!(
            bytes.windows(encoded.len()).any(|window| window == encoded),
            wanted.contains(token)
        );
    }
}

#[cfg(feature = "rendering")]
#[test]
fn can_resume_editing_after_a_blank_save() {
    let bytes = Document::create_plain_jtd("", LIMIT).unwrap();
    let mut core = crate::DocumentCore::from_bytes(&bytes).unwrap();
    assert_eq!(core.get_paragraph_count(0).unwrap(), 1);
    core.insert_text(0, 0, 0, "最初の行").unwrap();
    let saved = core.save_jtd(LIMIT).unwrap();
    assert_eq!(text(&saved), "最初の行");
    let mut again = crate::DocumentCore::from_bytes(&saved).unwrap();
    again.delete_text(0, 0, 0, 4).unwrap();
    assert_eq!(text(&again.save_jtd(LIMIT).unwrap()), "");
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn round_trips_the_first_literal_in_each_controlled_native_fixture() {
    let root = std::env::var_os("RJTD_SAVE_FIXTURES").unwrap();
    let mut tested = 0;
    let marker = "서울と東京😀";
    for file in std::fs::read_dir(root).unwrap() {
        let path = file.unwrap().path();
        if !matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("jtd" | "jtt" | "jttc")
        ) {
            continue;
        }
        let source = std::fs::read(&path).unwrap();
        let doc = parse_document(&source).unwrap();
        let at = doc
            .document_text_flow()
            .unwrap()
            .events()
            .iter()
            .find(|e| e.kind() == crate::DocumentTextFlowKind::Text && !e.text().is_empty())
            .unwrap_or_else(|| panic!("missing literal in {}", path.display()))
            .source_span()
            .unit_start();
        let edit = |doc: &Document, expected, replacement| {
            doc.prepare_original_text_edits(
                &[DocumentTextEdit {
                    unit_start: at,
                    expected,
                    replacement,
                }],
                LIMIT,
            )
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        };
        let saved = edit(&doc, "", marker);
        assert_eq!(text(&saved).replacen(marker, "", 1), text(&source));
        let restored = edit(&parse_document(&saved).unwrap(), marker, "");
        let after = parse_document(&restored).unwrap();
        let original_inner = doc.source_containers().last().unwrap().bytes();
        let after_inner = after.source_containers().last().unwrap().bytes();
        for entry in inspect_cfb_directory(original_inner).unwrap() {
            if entry.kind() == CfbDirectoryEntryKind::Stream {
                let name = entry.path().unwrap();
                assert!(
                    read_cfb_stream(original_inner, name).unwrap()
                        == read_cfb_stream(after_inner, name).unwrap(),
                    "{}: {name}",
                    path.display()
                );
            }
        }
        tested += 1;
    }
    assert!(tested > 0);
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn whole_text_edits_do_not_duplicate_or_rewrite_cached_vertical_digits() {
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    let bytes = std::fs::read(root.join("writing-tatechuyoko.jtd")).unwrap();
    let source = parse_document(&bytes).unwrap();
    let payload = read_document_text_payload(&bytes).unwrap();
    let visible = crate::document_text_with_source_breaks(&payload);
    assert_ne!(visible, payload.text());
    assert_eq!(source.save_jtd_with_text(&visible, LIMIT).unwrap(), bytes);
    let next = format!("😀{visible}終");
    let changed = source.save_jtd_with_text(&next, LIMIT).unwrap();
    assert_eq!(
        crate::document_text_with_source_breaks(&read_document_text_payload(&changed).unwrap()),
        next
    );
    assert!(source.save_jtd_with_text(payload.text(), LIMIT).is_err());
}

#[cfg(feature = "rendering")]
#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn native_paragraph_model_can_edit_and_reopen() {
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    for name in [
        "plain-body-font14",
        "pages-automatic",
        "writing-vertical",
        "character-style-runs",
    ] {
        let original = std::fs::read(root.join(format!("{name}.jtd"))).unwrap();
        let mut core = crate::DocumentCore::from_bytes(&original).unwrap();
        core.insert_text(0, 0, 0, "새文😀").unwrap();
        let saved = core
            .save_jtd(LIMIT)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(text(&saved), format!("새文😀{}", text(&original)));
        let mut reopened = crate::DocumentCore::from_bytes(&saved).unwrap();
        reopened.delete_text(0, 0, 0, 3).unwrap();
        assert_eq!(text(&reopened.save_jtd(LIMIT).unwrap()), text(&original));
    }
}

#[cfg(feature = "rendering")]
#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn paragraph_edits_in_the_presence_of_ruby_controls_and_table_cells() {
    use crate::DocumentCore;
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    for (name, target) in [
        ("ruby-footnote", None),
        ("table-1x3", Some("R01C01")),
        ("image-inline", None),
        ("fields-bookmark-link", None),
    ] {
        let raw = std::fs::read(root.join(format!("{name}.jtd"))).unwrap();
        let mut core = DocumentCore::from_bytes(&raw).unwrap();
        let doc = core.document();
        let (row, offset) = doc
            .blocks()
            .iter()
            .enumerate()
            .find_map(|(row, block)| {
                let Block::Paragraph(p) = block else {
                    return None;
                };
                let mut offset = 0;
                for item in p.inlines() {
                    match item {
                        Inline::Text(t) => {
                            if !t.text().is_empty()
                                && target.is_none_or(|s| t.text().contains(s))
                                && t.source_span().is_some_and(|s| {
                                    s.unit_end() - s.unit_start() == t.text().encode_utf16().count()
                                })
                            {
                                let leading = target
                                    .and_then(|s| t.text().split_once(s))
                                    .map_or(0, |(left, _)| left.chars().count() as u32);
                                return Some((row as u32, offset + leading));
                            }
                            offset += t.text().chars().count() as u32;
                        }
                        Inline::Ruby(r) => offset += r.base_text().chars().count() as u32,
                        _ => {}
                    }
                }
                None
            })
            .unwrap_or_else(|| panic!("no matching paragraph in {name}"));
        core.insert_text(0, row, offset, "追加😀").unwrap();
        let saved = core
            .save_jtd(LIMIT)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let after = DocumentCore::from_bytes(&saved).unwrap();
        assert_eq!(after.plain_text(), core.plain_text());
        assert_eq!(text(&saved).replacen("追加😀", "", 1), text(&raw));
        if let Some(target) = target {
            assert!(text(&saved).contains(&format!("追加😀{target}")));
        }
        if name == "ruby-footnote" {
            assert!(after.document().blocks().iter().any(|block| {
                let Block::Paragraph(p) = block else {
                    return false;
                };
                p.inlines()
                    .iter()
                    .any(|i| matches!(i, Inline::Ruby(r) if r.annotation_text() == "にほんご"))
            }));
        }
    }
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn replacing_many_automatic_pages_moves_flags_to_verified_row_slots() {
    use rjtd_core::layout_mark::line_mark::LineMarkDeltas;
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    let source = std::fs::read(root.join("pages-automatic.jtd")).unwrap();
    let doc = parse_document(&source).unwrap();
    let old = text(&source);
    let pages = read_cfb_stream(&source, "/PageMark").unwrap();
    for (next, expected) in [
        ("東京\n한글\n終".to_string(), vec![0]),
        (format!("\n先頭\n{old}"), vec![0, 40, 80]),
        (vec!["行"; 125].join("\n"), vec![0, 40, 80, 120]),
    ] {
        let saved = doc.save_jtd_with_text(&next, LIMIT).unwrap();
        let lines = read_cfb_stream(&saved, "/LineMark").unwrap();
        let marks = LineMarkDeltas::new(&lines);
        assert_eq!(text(&saved), next);
        assert_eq!(marks.complete_count(), Some(next.split('\n').count() + 1));
        let starts: Vec<_> = marks
            .intervals()
            .filter(|r| r.flag_word & 1 != 0)
            .map(|r| r.record_index)
            .collect();
        assert_eq!(starts, expected);
        assert_eq!(read_cfb_stream(&saved, "/PageMark").unwrap(), pages);
        let restored = parse_document(&saved)
            .unwrap()
            .save_jtd_with_text(&old, LIMIT)
            .unwrap();
        assert_eq!(
            read_cfb_stream(&restored, "/LineMark").unwrap(),
            read_cfb_stream(&source, "/LineMark").unwrap()
        );
    }
    assert!(
        doc.save_jtd_with_text(&vec!["行"; 170].join("\n"), LIMIT)
            .is_err()
    );
}

fn font_at(doc: &Document, unit: usize) -> Option<String> {
    let span = crate::TextSourceSpan::new(unit * 2, unit * 2 + 2, unit, unit + 1);
    Some(
        doc.text_character_style_source_candidate(&span)?
            .font()?
            .1
            .to_owned(),
    )
}

#[test]
fn adds_a_font_table_and_restores_nonselected_text() {
    let input = Document::create_plain_jtd("a😀서울b東京c", LIMIT).unwrap();
    let doc = parse_document(&input).unwrap();
    let first = JtdFontEdit {
        unit_start: 17,
        expected: "😀서울",
        family: "Apple SD Gothic Neo",
    };
    let second = JtdFontEdit {
        unit_start: 22,
        expected: "東京",
        family: "ヒラギノ明朝 ProN",
    };
    let bytes = doc
        .prepare_original_font_edits(&[first, second], LIMIT)
        .unwrap();
    let result = parse_document(&bytes).unwrap();
    assert_eq!(result.fonts().len(), 2);
    assert_eq!(result.plain_text(), doc.plain_text());
    assert_eq!(
        result.text_font_runs(),
        [(17..21, first.family), (22..24, second.family)]
    );
    assert_eq!(font_at(&result, 16), None);
    assert_eq!(font_at(&result, 19).as_deref(), Some(first.family));
    assert_eq!(font_at(&result, 21), None);
    assert_eq!(font_at(&result, 23).as_deref(), Some(second.family));
    assert_eq!(font_at(&result, 24), None);
    let swapped = result
        .prepare_original_font_edits(
            &[JtdFontEdit {
                family: second.family,
                ..first
            }],
            LIMIT,
        )
        .unwrap();
    let again = parse_document(&swapped).unwrap();
    assert_eq!(again.fonts(), result.fonts());
    assert_eq!(font_at(&again, 19).as_deref(), Some(second.family));
    assert_eq!(font_at(&again, 21), None);
    assert_eq!(font_at(&again, 23).as_deref(), Some(second.family));
    assert!(
        doc.prepare_original_font_edits(&[first, first], LIMIT)
            .is_err()
    );
    assert!(
        doc.prepare_original_font_edits(&[second, first], LIMIT)
            .is_err()
    );
    assert!(
        doc.prepare_original_font_edits(
            &[JtdFontEdit {
                expected: "stale",
                ..first
            }],
            LIMIT
        )
        .is_err()
    );
    assert_eq!(doc.save_jtd(LIMIT).unwrap(), input);
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn appends_font_to_real_jtd_and_preserves_every_original_font() {
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    for name in [
        "plain-body-font14",
        "character-font-runs",
        "character-style-runs",
    ] {
        let input = std::fs::read(root.join(format!("{name}.jtd"))).unwrap();
        let doc = parse_document(&input).unwrap();
        let first = text(&input).chars().next().unwrap().to_string();
        let edit = JtdFontEdit {
            unit_start: 16,
            expected: &first,
            family: "Noto Sans CJK KR",
        };
        let bytes = doc.prepare_original_font_edits(&[edit], LIMIT).unwrap();
        let after = parse_document(&bytes).unwrap();
        assert_eq!(after.fonts().len(), doc.fonts().len() + 1);
        assert!(after.fonts().starts_with(doc.fonts()));
        assert_eq!(font_at(&after, 16).as_deref(), Some(edit.family));
        assert_eq!(font_at(&after, 17), font_at(&doc, 17));
        assert_eq!(after.plain_text(), doc.plain_text());
        assert_eq!(
            after.prepare_original_font_edits(&[edit], LIMIT).unwrap(),
            bytes
        );
    }
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn registers_a_family_on_each_controlled_first_printable_literal() {
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    let mut cases = 0;
    let mut without_text = 0;
    for path in std::fs::read_dir(root).unwrap().map(|e| e.unwrap().path()) {
        if !matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("jtd" | "jtt" | "jttc")
        ) {
            continue;
        }
        let source = std::fs::read(&path).unwrap();
        let doc = parse_document(&source).unwrap();
        let first = doc
            .document_text_flow()
            .unwrap()
            .events()
            .iter()
            .filter(|e| e.kind() == crate::DocumentTextFlowKind::Text)
            .find_map(|e| {
                let (i, c) = e
                    .text()
                    .char_indices()
                    .find(|(_, c)| !c.is_control() && !c.is_whitespace())?;
                Some((
                    e.unit_start() + e.text()[..i].encode_utf16().count(),
                    c.to_string(),
                ))
            });
        let Some((at, literal)) = first else {
            without_text += 1;
            continue;
        };
        let edit = JtdFontEdit {
            unit_start: at,
            expected: &literal,
            family: "Nihime Test Sans",
        };
        let copy = doc
            .prepare_original_font_edits(&[edit], LIMIT)
            .unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        let result = parse_document(&copy).unwrap();
        assert_eq!(result.plain_text(), doc.plain_text());
        assert_eq!(
            result.source_containers().len(),
            doc.source_containers().len()
        );
        assert!(result.fonts().starts_with(doc.fonts()));
        assert_eq!(font_at(&result, at).as_deref(), Some(edit.family));
        assert!(
            result
                .text_font_runs()
                .iter()
                .any(|(range, name)| range.contains(&at) && *name == edit.family)
        );
        cases += 1;
    }
    assert!(cases > 0);
    eprintln!(
        "Font registration: {cases} saved and reopened; {without_text} without a printable body"
    );
}

#[test]
fn compound_faces_keep_outer_runs_and_restore_all_attributes() {
    use crate::{DocumentSourceFontSize, JtdColor, JtdFace, JtdScript};
    let source = Document::create_plain_jtd("X文😀Z", LIMIT).unwrap();
    let doc = parse_document(&source).unwrap();
    for mask in 0..8 {
        for script in [
            JtdScript::Normal,
            JtdScript::Superscript,
            JtdScript::Subscript,
        ] {
            let face = JtdFace {
                bold: mask & 1 != 0,
                italic: mask & 2 != 0,
                underline: mask & 4 != 0,
                script,
            };
            let edit = JtdStyleEdit {
                unit_start: 17,
                expected: "文😀",
                family: Some("Example Face"),
                face: Some(face),
                size_mm100: Some(600),
                color: Some(JtdColor::Rgb([0x12, 0x34, 0x56])),
            };
            let copy = doc.prepare_original_style_edits(&[edit], LIMIT).unwrap();
            let edited = parse_document(&copy).unwrap();
            let runs = edited.text_style_runs();
            assert_eq!(runs.len(), 3);
            let r = &runs[1];
            assert_eq!(r.units, 17..20);
            assert_eq!(r.style.bold_candidate(), face.bold);
            assert_eq!(r.style.italic_candidate(), face.italic);
            assert_eq!(r.style.underline_candidate(), face.underline);
            assert_eq!(
                r.style.script_candidate(),
                match script {
                    JtdScript::Normal => None,
                    JtdScript::Superscript => Some("super"),
                    JtdScript::Subscript => Some("sub"),
                }
            );
            assert_eq!(r.style.font().unwrap().1, "Example Face");
            assert_eq!(r.size, Some(DocumentSourceFontSize::Mm100(600)));
            assert_eq!(r.foreground_bgr, Some(0x563412));
            for outer in [&runs[0], &runs[2]] {
                assert!(
                    !outer.style.bold_candidate()
                        && !outer.style.italic_candidate()
                        && !outer.style.underline_candidate()
                );
                assert_eq!(outer.style.script_candidate(), None);
                assert_eq!(outer.size, Some(DocumentSourceFontSize::Default));
                assert_eq!(outer.foreground_bgr, None);
                assert_eq!(outer.style.font(), None);
            }
            assert!(
                doc.prepare_original_style_edits(&[edit, edit], LIMIT)
                    .is_err()
            );
        }
    }
}

#[test]
fn paragraph_and_reading_change_together_without_touching_base_units() {
    use crate::{
        JtdAfterSpace, JtdAlignment, JtdControlEdit::*, JtdLineSpacing, JtdParagraphFormat,
        JtdReading,
    };
    let data = Document::create_plain_jtd("東西\n空", LIMIT).unwrap();
    let doc = parse_document(&data).unwrap();
    let attrs = JtdParagraphFormat {
        alignment: JtdAlignment::Center,
        line: JtdLineSpacing::Permille(1400),
        after: JtdAfterSpace::Mm100(310),
        first_mm100: 0,
        continuing_mm100: 500,
    };
    let reading = JtdReading {
        text: "とうざい",
        below: false,
    };
    let copy = doc
        .prepare_original_control_edits(
            &[
                Paragraph {
                    unit_start: 16,
                    format: attrs,
                },
                Ruby {
                    unit_start: 16,
                    expected: "東西",
                    previous: None,
                    reading: Some(reading),
                },
                Paragraph {
                    unit_start: 19,
                    format: JtdParagraphFormat {
                        alignment: JtdAlignment::Right,
                        ..Default::default()
                    },
                },
            ],
            LIMIT,
        )
        .unwrap();
    let edited = parse_document(&copy).unwrap();
    assert_eq!(edited.plain_text(), doc.plain_text());
    let event = &edited.document_text_flow().unwrap().events()[0];
    assert_eq!(
        JtdParagraphFormat::from_record(event.raw_words()),
        Some(attrs)
    );
    let Block::Paragraph(p) = &edited.blocks()[0] else {
        panic!()
    };
    let Inline::Ruby(r) = &p.inlines()[0] else {
        panic!()
    };
    assert_eq!(r.annotation_text(), reading.text);
    let unit_start = r.base_source_span().unwrap().unit_start();
    // A ruby record length of 12 must not be confused with a page break.
    assert!(
        edited
            .prepare_original_control_edits(
                &[Paragraph {
                    unit_start: unit_start - 19 + 3,
                    format: attrs,
                }],
                LIMIT
            )
            .is_err()
    );
    let bad = Ruby {
        unit_start,
        expected: "東西",
        previous: Some(JtdReading {
            text: "bad",
            below: false,
        }),
        reading: None,
    };
    assert!(
        edited
            .prepare_original_control_edits(&[bad], LIMIT)
            .is_err()
    );
    let copy = edited
        .prepare_original_character_style(unit_start, "東西", JtdCharacterStyle::Bold, LIMIT)
        .unwrap();
    let edited = parse_document(&copy).unwrap();
    let edit = Ruby {
        unit_start,
        expected: "東西",
        previous: Some(reading),
        reading: None,
    };
    let copy = edited
        .prepare_original_control_edits(&[edit], LIMIT)
        .unwrap();
    let edited = parse_document(&copy).unwrap();
    assert_eq!(edited.plain_text(), doc.plain_text());
    let Block::Paragraph(p) = &edited.blocks()[0] else {
        panic!()
    };
    let Inline::Text(r) = &p.inlines()[0] else {
        panic!()
    };
    assert!(
        edited
            .text_character_style_source_candidate(r.source_span().unwrap())
            .unwrap()
            .bold_candidate()
    );
}

#[test]
#[ignore = "requires RJTD_SAVE_FIXTURES"]
fn native_paragraph_and_reading_controls_keep_structural_neighbors() {
    use crate::{JtdAlignment, JtdControlEdit::*, JtdParagraphFormat, JtdReading};
    for name in [
        "paragraph-after-space",
        "paragraph-first-indent",
        "ruby-footnote",
        "plain-body-font14",
    ] {
        let data = std::fs::read(
            std::path::Path::new(&std::env::var_os("RJTD_SAVE_FIXTURES").unwrap())
                .join(format!("{name}.jtd")),
        )
        .unwrap();
        let doc = parse_document(&data).unwrap();
        let edit = if name == "ruby-footnote" {
            Ruby {
                unit_start: 35,
                expected: "日本語",
                previous: Some(JtdReading {
                    text: "にほんご",
                    below: false,
                }),
                reading: Some(JtdReading {
                    text: "にっぽんご",
                    below: true,
                }),
            }
        } else {
            Paragraph {
                unit_start: 16,
                format: JtdParagraphFormat {
                    alignment: JtdAlignment::Right,
                    first_mm100: 300,
                    ..Default::default()
                },
            }
        };
        let copy = doc
            .prepare_original_control_edits(&[edit], LIMIT)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let edited = parse_document(&copy).unwrap();
        assert_eq!(edited.plain_text(), doc.plain_text());
        if name == "ruby-footnote" {
            let Block::Paragraph(p) = &edited.blocks()[0] else {
                panic!()
            };
            let Inline::Ruby(r) = &p.inlines()[0] else {
                panic!()
            };
            assert!(r.below_base_candidate());
            assert_eq!(r.annotation_text(), "にっぽんご");
            assert_eq!(
                edited.footnote_text_candidates().len(),
                doc.footnote_text_candidates().len()
            );
        }
    }
}

#[test]
fn new_view_binds_the_default_face_across_header_and_paper_changes() {
    let mut setup = JtdPageSetup {
        size: [21000, 29700],
        margins: [2000; 4],
        vertical: false,
    };
    let raw = Document::create_plain_jtd("ABC 123", LIMIT).unwrap();
    let page = parse_document(&raw)
        .unwrap()
        .prepare_original_page_setup(setup, LIMIT)
        .unwrap();
    let header = parse_document(&page)
        .unwrap()
        .prepare_original_running_text(
            JtdRunningText {
                header: "表題",
                ..Default::default()
            },
            LIMIT,
        )
        .unwrap();
    setup.vertical = true;
    let vertical = parse_document(&header)
        .unwrap()
        .prepare_original_page_setup(setup, LIMIT)
        .unwrap();
    for bytes in [&page, &header, &vertical] {
        let doc = parse_document(bytes).unwrap();
        let id = crate::document_text_text_style::default_font_id(&doc).unwrap();
        assert_eq!(id, 1);
        assert!(
            doc.fonts()
                .iter()
                .any(|f| f.id() == id && f.name() == "BIZ UDPGothic")
        );
        assert_eq!(doc.text_font_runs(), vec![(16..23, "BIZ UDPGothic")]);
        assert_eq!(doc.save_jtd(LIMIT).unwrap(), *bytes);
    }
}

#[test]
fn page_view_creation_and_orientation_are_independent_of_direction() {
    let mut data = Document::create_plain_jtd("縦組み\nA", LIMIT).unwrap();
    for (size, vertical) in [
        ([29700, 21000], true),
        ([18200, 25700], true),
        ([42000, 29700], false),
        ([21000, 29700], false),
    ] {
        let doc = parse_document(&data).unwrap();
        let setup = JtdPageSetup {
            size,
            margins: [1700, 2500, 3100, 1530],
            vertical,
        };
        data = doc.prepare_original_page_setup(setup, LIMIT).unwrap();
        let checked = parse_document(&data).unwrap();
        assert_eq!(
            checked.prepare_original_page_setup(setup, LIMIT).unwrap(),
            data
        );
    }
    let doc = parse_document(&data).unwrap();
    for size in [[2, 20000], [5000, 5000], [12000, 54000]] {
        assert!(
            doc.prepare_original_page_setup(
                JtdPageSetup {
                    size,
                    margins: [3000; 4],
                    vertical: false
                },
                LIMIT
            )
            .is_err()
        );
    }
}

#[test]
#[ignore = "requires RJTD_SAVE_FIXTURES"]
fn native_view_changes_leave_second_and_third_groups_exact() {
    for name in [
        "writing-horizontal-control",
        "writing-vertical",
        "page-landscape",
        "image-inline",
    ] {
        let src = std::fs::read(
            std::path::Path::new(&std::env::var_os("RJTD_SAVE_FIXTURES").unwrap())
                .join(format!("{name}.jtd")),
        )
        .unwrap();
        let doc = parse_document(&src).unwrap();
        let setup = JtdPageSetup {
            size: [21590, 27940],
            margins: [1000, 1500, 2000, 2500],
            vertical: name != "writing-vertical",
        };
        let copy = doc
            .prepare_original_page_setup(setup, LIMIT)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let tail = |d: &Document| {
            let v = d
                .unknown_styles()
                .iter()
                .find(|s| s.name() == Some("/DocumentViewStyles"))
                .unwrap()
                .payload();
            v[10 + u32::from_be_bytes(v[6..10].try_into().unwrap()) as usize..].to_vec()
        };
        let check = parse_document(&copy).unwrap();
        assert_eq!(tail(&check), tail(&doc));
        assert_eq!(
            doc.image_frame_candidates().len(),
            check.image_frame_candidates().len()
        );
    }
}

fn measured(rows: usize, per_page: usize, len: usize) -> Vec<crate::JtdLineStart> {
    (0..rows)
        .map(|i| crate::JtdLineStart {
            unit_start: 16 + i * len,
            page_start: i % per_page == 0,
        })
        .collect()
}

#[test]
fn only_edited_legacy_compact_copies_gain_viewer_metadata() {
    use crate::tests::support::cfb_with_streams;
    use rjtd_core::style_stream::summarize_style_stream;
    let setup = JtdPageSetup {
        size: [21000, 29700],
        margins: [2000; 4],
        vertical: false,
    };
    let plain = Document::create_plain_jtd("ABC", LIMIT).unwrap();
    let page = parse_document(&plain)
        .unwrap()
        .prepare_original_page_setup(setup, LIMIT)
        .unwrap();
    let header = parse_document(&page)
        .unwrap()
        .prepare_original_running_text(
            JtdRunningText {
                header: "Title",
                numbers: true,
                ..Default::default()
            },
            LIMIT,
        )
        .unwrap();
    let full = parse_document(&header)
        .unwrap()
        .prepare_original_line_layout(None, &measured(1, 1, 3), LIMIT)
        .unwrap();
    let get = |path| read_cfb_stream(&full, path).unwrap();
    // Reproduce the old, unclassified writer with a zero-filled settings
    // tail and an unresolved view default. Its active number position was
    // present even when the saved switch was off.
    let mut view = get("/DocumentViewStyles");
    let id = summarize_style_stream(&view)
        .records()
        .iter()
        .find(|r| r.code() == 0x1006)
        .unwrap()
        .offset()
        + 4
        + 5;
    view[id..id + 2].fill(255);
    let len = view.len() - 20;
    view.truncate(len + 12);
    view[len..len + 4].copy_from_slice(&2026u32.to_be_bytes());
    view.resize(len + 4 + 2026, 0);
    let original = |v: &[u8]| {
        cfb_with_streams(&[
            ("/DocumentText", &get("/DocumentText")),
            ("/DocumentViewStyles", v),
            ("/Header", &get("/Header")),
            ("/LineMark", &get("/LineMark")),
            ("/PaperMark", &get("/PaperMark")),
            ("/PageMark", &get("/PageMark")),
        ])
    };
    let old = original(&view);
    let doc = parse_document(&old).unwrap();
    assert_eq!(doc.compact_page_setup(), Some(setup));
    assert_eq!(doc.save_jtd(LIMIT).unwrap(), old);
    for body in ["春BC", "春風BC"] {
        let changed = doc.save_jtd_with_text(body, LIMIT).unwrap();
        let after = parse_document(&changed).unwrap();
        assert_eq!(text(&changed), body);
        assert_eq!(after.compact_page_setup(), Some(setup));
        assert!(
            !after
                .running_text_source_candidate()
                .unwrap()
                .page_number_enabled()
        );
        assert_eq!(
            read_cfb_stream(&changed, "/Header").unwrap(),
            get("/Header")
        );
        assert!(
            read_cfb_stream(&changed, "/\u{4}JSRV_SegmentInformation")
                .unwrap()
                .starts_with(b"VDA_DOC\0")
        );
        assert_eq!(
            crate::document_text_text_style::default_font_id(&after),
            Some(1)
        );
    }
    *view.last_mut().unwrap() = 1;
    let foreign = parse_document(&original(&view)).unwrap();
    assert_eq!(foreign.compact_page_setup(), None);
    let saved = foreign.save_jtd_with_text("春BC", LIMIT).unwrap();
    assert!(read_cfb_stream(&saved, "/\u{4}JSRV_SegmentInformation").is_err());
    assert_eq!(
        read_cfb_stream(&saved, "/DocumentViewStyles").unwrap(),
        view
    );
}

#[test]
fn measured_pagination_preserves_source_and_checks_unicode_boundaries() {
    use crate::JtdLineStart;
    let source = Document::create_plain_jtd("A😀文\nB", LIMIT).unwrap();
    let setup = JtdPageSetup {
        size: [21000, 29700],
        margins: [2000; 4],
        vertical: false,
    };
    let data = parse_document(&source)
        .unwrap()
        .prepare_original_page_setup(setup, LIMIT)
        .unwrap();
    let doc = parse_document(&data).unwrap();
    let line = |unit_start| JtdLineStart {
        unit_start,
        page_start: true,
    };
    let valid = [line(16), line(19), line(21)];
    for bad in [
        &[line(16), line(18), line(21)][..],
        &[line(16), line(19)],
        &[line(16), line(21), line(21)],
        &[line(16), line(999)],
        &[line(17)],
        &[],
    ] {
        assert!(doc.prepare_original_line_layout(None, bad, LIMIT).is_err());
    }
    let typed = doc
        .prepare_original_line_layout(None, &valid, LIMIT)
        .unwrap();
    assert_eq!(text(&typed), "A😀文\nB");
    assert_eq!(
        parse_document(&typed)
            .unwrap()
            .checked_line_layout()
            .as_deref(),
        Some(valid.as_slice())
    );
    #[cfg(feature = "rendering")]
    assert_eq!(
        crate::DocumentCore::from_bytes(&typed)
            .unwrap()
            .page_count(),
        3
    );
    let copy = parse_document(&typed)
        .unwrap()
        .prepare_original_line_layout(Some("A😀新\nC"), &valid, LIMIT)
        .unwrap();
    assert_eq!(text(&copy), "A😀新\nC");
}

#[test]
#[ignore = "requires RJTD_SAVE_FIXTURES"]
fn measured_pagination_grows_beyond_existing_slots_then_contracts() {
    let data = std::fs::read(
        std::path::Path::new(&std::env::var_os("RJTD_SAVE_FIXTURES").unwrap())
            .join("pages-automatic.jtd"),
    )
    .unwrap();
    let mut doc = parse_document(&data).unwrap();
    for (count, capacity) in [(201usize, 37usize), (2, 20), (350, 32)] {
        let next = vec!["東京"; count].join("\n");
        let rows = measured(count, capacity, 3);
        let copy = doc
            .prepare_original_line_layout(Some(&next), &rows, LIMIT)
            .unwrap();
        assert_eq!(text(&copy), next);
        let pages = count.div_ceil(capacity);
        let marks = read_cfb_stream(&copy, "/PageMark").unwrap();
        let paper = read_cfb_stream(&copy, "/PaperMark").unwrap();
        assert_eq!((marks.len() - 12) / 84, (paper.len() - 12) / 8);
        assert!((marks.len() - 12) / 84 >= pages + 2);
        #[cfg(feature = "rendering")]
        assert_eq!(
            crate::DocumentCore::from_bytes(&copy).unwrap().page_count(),
            pages as u32
        );
        doc = parse_document(&copy).unwrap();
    }
}

#[cfg(feature = "bitmap-images")]
fn graphic(format: ::image::ImageFormat) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let pixels = ::image::RgbImage::from_fn(17, 11, |x, y| {
        ::image::Rgb([(x * 13) as u8, (y * 19) as u8, 120])
    });
    pixels.write_to(&mut out, format).unwrap();
    out.into_inner()
}

#[cfg(feature = "bitmap-images")]
#[test]
fn new_picture_streams_and_resizing_preserve_data_and_anchors() {
    use crate::NativeImageMode::*;
    let png = graphic(::image::ImageFormat::Png);
    let jpeg = graphic(::image::ImageFormat::Jpeg);
    let data = Document::create_plain_jtd("例文\nA\nB", LIMIT).unwrap();
    let doc = parse_document(&data).unwrap();
    let p = JtdPicture {
        unit_start: 17,
        data: &png,
        mode: Inline,
        offset: [0; 2],
        width: 1620,
        gap: 200,
    };
    let q = JtdPicture {
        unit_start: 19,
        data: &jpeg,
        mode: Front,
        offset: [1100, 72],
        width: 2020,
        gap: 0,
    };
    assert!(
        doc.prepare_original_pictures(
            &[JtdPicture {
                data: &png[..24],
                ..p
            }],
            LIMIT
        )
        .is_err()
    );
    assert!(doc.prepare_original_pictures(&[p, p], LIMIT).is_err());
    assert!(doc.prepare_original_pictures(&[p], 1024).is_err());
    let copy = doc.prepare_original_pictures(&[p, q], LIMIT).unwrap();
    let d = parse_document(&copy).unwrap();
    let frames = d.image_frame_candidates();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[1].record_span().unit_start(), 46);
    let copy = d
        .prepare_original_pictures(
            &[
                JtdPicture { width: 3400, ..p },
                JtdPicture {
                    unit_start: 46,
                    mode: Wrap,
                    gap: 50,
                    ..q
                },
            ],
            LIMIT,
        )
        .unwrap();
    let d = parse_document(&copy).unwrap();
    assert_eq!(
        d.image_frame_candidates()[0].geometry_mm100(),
        [0, 0, 3400, 2200]
    );
    assert_eq!(d.image_frame_candidates()[1].mode(), Wrap);
    let contents = read_cfb_stream(&copy, "/EmbedItems/Embedding 1/Contents").unwrap();
    assert_eq!(&contents[46..46 + png.len()], &png);
    assert!(!contents[..46].contains(&b'\\'));
    assert_eq!(text(&copy), "例文\nA\nB");
}

#[cfg(feature = "bitmap-images")]
#[test]
#[ignore = "requires RJTD_SAVE_FIXTURES"]
fn resize_original_picture_frames_in_all_controlled_modes() {
    for name in [
        "image-inline",
        "image-floating-front",
        "image-floating-wrap",
    ] {
        let data = std::fs::read(
            std::path::Path::new(&std::env::var_os("RJTD_SAVE_FIXTURES").unwrap())
                .join(format!("{name}.jtd")),
        )
        .unwrap();
        let doc = parse_document(&data).unwrap();
        let f = &doc.image_frame_candidates()[0];
        let payload = &doc.object_stream_candidates()[f.image_index()].image_payload_spans()
            [f.payload_index()];
        let p = JtdPicture {
            unit_start: f.record_span().unit_start(),
            data: payload.payload(),
            mode: f.mode(),
            offset: [2648, 0],
            width: 4000,
            gap: 200,
        };
        let copy = doc
            .prepare_original_pictures(&[p], LIMIT)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(
            parse_document(&copy).unwrap().image_frame_candidates()[0].geometry_mm100(),
            [2648, 0, 4000, 2000]
        );
        let path = "/EmbedItems/Embedding 1/Contents";
        assert_eq!(
            read_cfb_stream(&copy, path).unwrap(),
            read_cfb_stream(&data, path).unwrap()
        );
    }
}

#[test]
fn grid_controls_empty_slots_spans_and_stale_values() {
    use crate::{JtdAlignment, JtdCellSpec as Cell, JtdTableSpec as Table};
    let mut table = Table {
        first_row: 1,
        rows: vec![vec![Cell::default(); 3]; 3],
    };
    table.rows[0][0] = Cell {
        alignment: JtdAlignment::Center,
        columns: 1,
        rows: 2,
    };
    table.rows[2][2].alignment = JtdAlignment::Right;
    let last = Table {
        first_row: 5,
        rows: vec![vec![Cell::default()]],
    };
    let specs = [table, last];
    for suffix in ["", "\n", "\nA"] {
        let body = format!("上\nA😀\t\tC\n\t\tD\n\t\t右\n中\n下{suffix}");
        let data = Document::create_jtd_with_tables(&body, &specs, LIMIT).unwrap();
        let doc = parse_document(&data).unwrap();
        let grids = doc.editable_table_sources().unwrap();
        assert_eq!(grids.len(), 2);
        assert_eq!(grids[0].rows[0].cells[0].spec, specs[0].rows[0][0]);
        assert_eq!(grids[0].rows[0].cells[0].units.len(), 3);
        assert_eq!(grids[1].trailing_break, !suffix.is_empty());
        assert_eq!(doc.save_jtd(LIMIT).unwrap(), data);
        assert!(Document::create_jtd_with_tables(&body, &specs, 100).is_err());
        let mut broken = read_document_text_stream(&data).unwrap();
        broken[grids[0].rows[1].boundary * 2 + 23] ^= 1;
        assert!(rjtd_core::document_text::read_table_sources(&broken).is_none());
    }
    let bad = "上\nA\t\tC\nlost\t\tD\n\t\t右\n中\n下";
    assert!(Document::create_jtd_with_tables(bad, &specs, LIMIT).is_err());
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn grid_controls_match_native_intervals() {
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    for (name, h, w) in [
        ("1x3", 1, 3),
        ("2x5", 2, 5),
        ("3x3", 3, 3),
        ("4x2", 4, 2),
        ("empty-cells", 2, 2),
        ("hard-linebreak", 2, 2),
        ("cell-line-spacing", 3, 2),
    ] {
        let raw = std::fs::read(root.join(format!("table-{name}.jtd"))).unwrap();
        let doc = parse_document(&raw).unwrap();
        let tables = doc
            .editable_table_sources()
            .unwrap_or_else(|| panic!("{name}"));
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].rows.len(), h);
        assert!(tables[0].rows.iter().all(|r| r.cells.len() == w));
        if matches!(name, "hard-linebreak" | "cell-line-spacing") {
            let row = &tables[0].rows[0];
            assert_eq!(row.cells[0].continuations.len(), 1);
            assert_eq!(row.extra_lines.len(), 1);
            let fixed = matches!(row.format.line, crate::JtdLineSpacing::FixedMm100(_));
            assert_eq!(fixed, name == "cell-line-spacing");
            let changed = doc
                .prepare_original_control_edits(
                    &[crate::JtdControlEdit::TableRow {
                        unit_start: row.data,
                        format: row.format,
                    }],
                    LIMIT,
                )
                .unwrap();
            assert_eq!(changed, raw);
        }
    }
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn native_table_insertion_keeps_non_layout_streams() {
    use crate::{JtdCellSpec, JtdLineStart, JtdTableSpec};
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    let initial = std::fs::read(root.join("plain-body-font14.jtd")).unwrap();
    let old = parse_document(&initial).unwrap();
    let body = text(&initial);
    let added = format!("A\tB\n\tC\n{body}");
    let mut tables = [JtdTableSpec {
        first_row: 0,
        rows: vec![vec![JtdCellSpec::default(); 2]; 2],
    }];
    tables[0].rows[0][0].rows = 2;
    let temp = Document::create_jtd_with_tables(&added, &tables, LIMIT).unwrap();
    let g = parse_document(&temp)
        .unwrap()
        .editable_table_sources()
        .unwrap()
        .remove(0);
    let row = |i| JtdLineStart {
        unit_start: i,
        page_start: i == 16,
    };
    let lines = [
        16,
        g.rows[0].data,
        g.rows[1].boundary,
        g.rows[1].data,
        g.footer,
        g.units.end,
    ]
    .map(row);
    let saved = old
        .prepare_original_table_layout(&added, &tables, &lines, LIMIT)
        .unwrap();
    let doc = parse_document(&saved).unwrap();
    assert_eq!(doc.checked_line_layout().unwrap(), lines);
    assert_eq!(doc.editable_table_sources().unwrap(), [g]);
    let restored = doc
        .prepare_original_table_layout(&body, &[], &[row(16)], LIMIT)
        .unwrap();
    assert_eq!(text(&restored), body);
    for s in old.raw_streams() {
        if !matches!(
            s.name(),
            "/DocumentText" | "/PageMark" | "/LineMark" | "/PaperMark"
        ) {
            assert_eq!(
                crate::raw_stream_bytes(&doc, s.name()),
                Some(s.bytes()),
                "{}",
                s.name()
            );
        }
    }
}

#[test]
fn grid_paint_restores_text_properties() {
    use crate::{JtdRulePreset as Pen, JtdTablePaint, JtdTableSpec};
    use rjtd_core::document_text::{DocumentTextStyleResolver, DocumentTextStyleTypedValue::*};
    let specs = [JtdTableSpec {
        first_row: 0,
        rows: vec![vec![Default::default(); 2]; 2],
    }];
    let data = Document::create_jtd_with_tables("A\tB\nC\tD\nE", &specs, LIMIT).unwrap();
    let doc = parse_document(&data).unwrap();
    let grid = doc.editable_table_sources().unwrap().remove(0);
    let a = grid.rows[0].cells[0].units.start;
    let b = grid.rows[0].cells[1].units.start;
    let mut data = doc
        .prepare_original_style_edits(
            &[JtdStyleEdit {
                unit_start: a,
                expected: "A",
                size_mm100: Some(500),
                family: Some("Nihime Test"),
                color: Some(crate::JtdColor::Rgb([1, 2, 3])),
                ..Default::default()
            }],
            LIMIT,
        )
        .unwrap();
    for preset in [Pen::Thick, Pen::Dashed, Pen::Thin] {
        let paint = JtdTablePaint {
            preset,
            color: [255, 0, 0],
            edges: vec![vec![11, 15], vec![14, 15]],
        };
        let doc = parse_document(&data).unwrap();
        let after = doc
            .prepare_original_table_paints(&[Some(paint.clone())], LIMIT)
            .unwrap();
        let got = parse_document(&after).unwrap();
        assert_eq!(got.editable_table_paints().unwrap(), vec![Some(paint)]);
        assert_eq!(text(&after), text(&data));
        let resolver = DocumentTextStyleResolver::from_document_text_bytes(
            crate::document_text_raw_stream(&got).unwrap(),
        );
        for (at, id, want) in [
            (grid.rows[0].boundary + 9, 17, U32(255)),
            (grid.rows[1].boundary + 9, 6, U8(1)),
            (a, 2, U16(500)),
            (a, 15, U32(0x030201)),
            (b, 2, U16(0)),
            (b, 15, U32(u32::MAX)),
        ] {
            assert_eq!(resolver.uniform_value_in_range(at, at + 1, id), Some(want));
        }
        assert_eq!(font_at(&got, a).as_deref(), Some("Nihime Test"));
        data = after;
    }
}

#[test]
fn running_text_and_policy_survive_sheet_changes() {
    let mut setup = JtdPageSetup {
        size: [21000, 29700],
        margins: [2100; 4],
        vertical: false,
    };
    let mut data = parse_document(&Document::create_plain_jtd("A\nB\nC", LIMIT).unwrap())
        .unwrap()
        .prepare_original_page_setup(setup, LIMIT)
        .unwrap();
    for options in [
        JtdRunningText {
            numbers: true,
            ..Default::default()
        },
        JtdRunningText {
            header: "東京",
            hide_first: true,
            ..Default::default()
        },
        JtdRunningText {
            footer: "경기",
            even_footer: "大阪",
            even_header: "Seoul",
            facing: true,
            hide_first: true,
            numbers: true,
            ..Default::default()
        },
        JtdRunningText::default(),
    ] {
        data = parse_document(&data)
            .unwrap()
            .prepare_original_running_text(options, LIMIT)
            .unwrap();
        let doc = parse_document(&data).unwrap();
        assert_eq!(doc.compact_page_setup(), Some(setup));
        let mut view = read_cfb_stream(&data, "/DocumentViewStyles").unwrap();
        let end = 6 + u32::from_be_bytes(view[6..10].try_into().unwrap()) as usize;
        // The viewer must encounter the terminator immediately after the
        // record. Padding a native-sized settings buffer makes it unreadable.
        let flag = 2 * u8::from(options.numbers);
        let expected = [
            0x10, 2, 0, 0, 0, 16, 0, 3, 0, 8, 0, 0, 0, 1, 0, 0, 0, flag, 255, 255, 0, 0,
        ];
        assert!(view.ends_with(&expected));
        let setting = crate::document_text::running_number_setting;
        assert_eq!(setting(&view[end..]), Some(options.numbers));
        view.pop();
        assert_eq!(setting(&view[end..]), None);
        view.push(1);
        assert_eq!(setting(&view[end..]), None);
        assert_eq!(
            doc.prepare_original_running_text(options, LIMIT).unwrap(),
            data
        );
        let old = doc.running_text_source_candidate().unwrap();
        let pos =
            crate::document_text_text_style::document_view_style_payload(&doc, 0x3106).unwrap();
        let [hi, lo] = old.page_number_distance_mm100().to_be_bytes();
        if options.numbers {
            assert_eq!(pos, [3, 0, 9, 1, hi, lo]);
        } else {
            assert_eq!(pos, [3, 0, 8, hi, lo]);
        }
        setup.size.swap(0, 1);
        setup.vertical = !setup.vertical;
        data = doc.prepare_original_page_setup(setup, LIMIT).unwrap();
        let moved = parse_document(&data).unwrap();
        assert_eq!(moved.compact_page_setup(), Some(setup));
        assert_eq!(moved.running_text_source_candidate().unwrap(), old);
        assert!(
            moved
                .prepare_original_running_text(
                    JtdRunningText {
                        header: "Bad\nline",
                        ..options
                    },
                    LIMIT
                )
                .is_err()
        );
    }
}

#[test]
#[ignore = "requires RJTD_SAVE_FIXTURES"]
fn native_running_slots_retain_layout_and_private_settings() {
    for name in [
        "running-header-footer",
        "running-first-page-off",
        "running-odd-even",
        "plain-body-font14",
    ] {
        let data = std::fs::read(
            std::path::Path::new(&std::env::var_os("RJTD_SAVE_FIXTURES").unwrap())
                .join(format!("{name}.jtd")),
        )
        .unwrap();
        let before = parse_document(&data).unwrap();
        let options = JtdRunningText {
            header: "편집",
            footer: "Updated",
            numbers: true,
            ..Default::default()
        };
        let copy = before
            .prepare_original_running_text(options, LIMIT)
            .unwrap_or_else(|e| panic!("{name} {e:?}"));
        let after = parse_document(&copy).unwrap();
        assert_eq!(
            after.running_text_source_candidate().unwrap().slots().len(),
            3
        );
        if let Some(old) = before.running_text_source_candidate() {
            let new = after.running_text_source_candidate().unwrap();
            assert_eq!(
                new.page_number_distance_mm100(),
                old.page_number_distance_mm100()
            );
            assert_eq!(new.header_distances_mm100(), old.header_distances_mm100());
            assert_eq!(new.footer_distances_mm100(), old.footer_distances_mm100());
        }
        let trailer = |src: &[u8]| {
            let v = read_cfb_stream(src, "/DocumentViewStyles").unwrap();
            v[v.len() - 2014..].to_vec()
        };
        assert_eq!(trailer(&data), trailer(&copy));
        let hidden = after
            .prepare_original_running_text(
                JtdRunningText {
                    numbers: false,
                    ..options
                },
                LIMIT,
            )
            .unwrap();
        let off = parse_document(&hidden).unwrap();
        let placement = crate::document_text_text_style::document_view_style_payload;
        let active = placement(&after, 0x3106).unwrap();
        assert_eq!(
            placement(&off, 0x3106).unwrap(),
            [3, 0, 8, active[4], active[5]]
        );
        assert_eq!(placement(&off, 0x3107), placement(&after, 0x3107));
        assert_eq!(trailer(&hidden), trailer(&data));
        let shown = off.prepare_original_running_text(options, LIMIT).unwrap();
        assert_eq!(
            read_cfb_stream(&shown, "/DocumentViewStyles").unwrap(),
            read_cfb_stream(&copy, "/DocumentViewStyles").unwrap()
        );
        assert_eq!(
            read_cfb_stream(&data, "/DocumentText").unwrap(),
            read_cfb_stream(&copy, "/DocumentText").unwrap()
        );
    }
}

#[test]
fn vertical_numbers_are_one_bound_pair_and_keep_both_digits() {
    let make = |unit_start, expected, enabled| crate::JtdControlEdit::Tatechuyoko {
        unit_start,
        expected,
        enabled,
    };
    let data = Document::create_plain_jtd("2026年12月", LIMIT).unwrap();
    let doc = parse_document(&data).unwrap();
    let saved = doc
        .prepare_original_control_edits(
            &[
                make(16, "20", true),
                make(18, "26", true),
                make(21, "12", true),
            ],
            LIMIT,
        )
        .unwrap();
    let grouped = parse_document(&saved).unwrap();
    let values = grouped.tatechuyoko_candidates();
    assert_eq!(
        values.iter().map(|v| v.text()).collect::<Vec<_>>(),
        ["20", "26", "12"]
    );
    let remove = values
        .iter()
        .map(|v| make(v.value_span().unit_start(), v.text(), false))
        .collect::<Vec<_>>();
    let plain = grouped
        .prepare_original_control_edits(&remove, LIMIT)
        .unwrap();
    assert_eq!(text(&plain), "2026年12月");
    assert!(
        doc.prepare_original_control_edits(&[make(16, "21", true)], LIMIT)
            .is_err()
    );
    assert!(
        doc.prepare_original_control_edits(&[make(16, "20", false)], LIMIT)
            .is_err()
    );
    assert!(
        doc.prepare_original_control_edits(&[make(16, "20", true), make(17, "02", true)], LIMIT)
            .is_err()
    );
}

#[test]
fn links_new_note_rebases_marker_and_retains_the_body_when_editing() {
    let data = Document::create_plain_jtd("文字*1本文", LIMIT).unwrap();
    let doc = parse_document(&data).unwrap();
    assert!(doc.prepare_original_footnote(16, "text", LIMIT).is_err());
    let made = doc.prepare_original_footnote(18, "test", LIMIT).unwrap();
    let doc = parse_document(&made).unwrap();
    let moved = doc
        .prepare_original_text_edits(
            &[DocumentTextEdit {
                unit_start: 16,
                expected: "文字",
                replacement: "本日の文字😀",
            }],
            LIMIT,
        )
        .unwrap();
    let doc = parse_document(&moved).unwrap();
    let notes = doc.footnote_text_candidates();
    assert_eq!(notes[0].body_record_offset(), 7);
    let saved = doc
        .prepare_original_footnote(
            notes[0].body_marker_span().unit_start() + 1,
            "각주を変更しました",
            LIMIT,
        )
        .unwrap();
    for name in ["/DocumentText", "/FootnoteLink"] {
        assert_eq!(
            read_cfb_stream(&moved, name).unwrap(),
            read_cfb_stream(&saved, name).unwrap()
        );
    }
}

#[test]
#[ignore = "requires RJTD_SAVE_FIXTURES"]
fn revises_native_note_without_rewriting_marker_styles() {
    let path = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap())
        .join("ruby-footnote.jtd");
    let bytes = std::fs::read(path).unwrap();
    let doc = parse_document(&bytes).unwrap();
    let note = doc.footnote_text_candidates().remove(0);
    let at = note.body_marker_span().unit_start() + 1;
    let copy = doc
        .prepare_original_footnote(at, "新しい脚注の内容です。", LIMIT)
        .unwrap();
    for name in ["/DocumentText", "/FootnoteLink", "/DocumentViewStyles"] {
        assert_eq!(
            read_cfb_stream(&bytes, name).unwrap(),
            read_cfb_stream(&copy, name).unwrap()
        );
    }
    let restored = parse_document(&copy)
        .unwrap()
        .prepare_original_footnote(at, note.text(), LIMIT)
        .unwrap();
    assert_eq!(
        read_cfb_stream(&restored, "/Footnote").unwrap(),
        read_cfb_stream(&bytes, "/Footnote").unwrap()
    );
}

#[cfg(feature = "rendering")]
#[test]
fn measured_grid_renders_one_pass_with_merged_edges_and_styled_cells() {
    use crate::{DocumentCore, JtdAlignment, JtdCellSpec, JtdColor, JtdTableSpec};
    let mut table = JtdTableSpec {
        first_row: 1,
        rows: vec![vec![JtdCellSpec::default(); 2]; 2],
    };
    table.rows[0][0].columns = 2;
    assert!(
        Document::create_jtd_with_tables(
            "Before\nHeadline\t\nLeft\tRight\nAfter",
            std::slice::from_ref(&table),
            LIMIT
        )
        .is_err()
    );
    table.rows[0][0].columns = 1;
    table.rows[0][0].rows = 2;
    table.rows[0][0].alignment = JtdAlignment::Center;
    let data =
        Document::create_jtd_with_tables("Before\nHeadline\tLeft\n\tRight\nAfter", &[table], LIMIT)
            .unwrap();
    let doc = parse_document(&data).unwrap();
    let g = doc.editable_table_sources().unwrap().remove(0);
    let rows = [
        16,
        g.rows[0].boundary,
        g.rows[0].data,
        g.rows[1].boundary,
        g.rows[1].data,
        g.footer,
        g.units.end,
    ]
    .map(|unit_start| JtdLineStart {
        unit_start,
        page_start: unit_start == 16,
    });
    let mut split_cell = rows.to_vec();
    split_cell.insert(
        3,
        JtdLineStart {
            unit_start: g.rows[0].cells[0].units.start + 2,
            page_start: false,
        },
    );
    assert!(
        doc.prepare_original_line_layout(None, &split_cell, LIMIT)
            .is_err()
    );
    let styled = doc
        .prepare_original_style_edits(
            &[JtdStyleEdit {
                unit_start: g.rows[0].cells[0].units.start,
                expected: "Headline",
                color: Some(JtdColor::Rgb([17, 34, 51])),
                ..Default::default()
            }],
            LIMIT,
        )
        .unwrap();
    let setup = JtdPageSetup {
        size: [21000, 29700],
        margins: [2000; 4],
        vertical: false,
    };
    let sheet = parse_document(&styled)
        .unwrap()
        .prepare_original_page_setup(setup, LIMIT)
        .unwrap();
    let written = parse_document(&sheet)
        .unwrap()
        .prepare_original_line_layout(None, &rows, LIMIT)
        .unwrap();
    let core = DocumentCore::from_bytes(&written).unwrap();
    let svg = core.render_page_svg(0).unwrap();
    assert!(svg.contains("rjtd-native-rule-borders"));
    assert_eq!(svg.matches("compact-cell-interval").count(), 3);
    assert!(svg.contains("#112233"));
    for value in ["Before", "Headline", "Left", "Right", "After"] {
        assert_eq!(
            svg.matches(&format!(">{value}</text>")).count(),
            1,
            "{value}"
        );
    }
    let marks: Vec<_> = core
        .page_lines(0)
        .unwrap()
        .iter()
        .map(|line| line.indexed_top_mm100.unwrap())
        .collect();
    assert!(marks.windows(2).all(|v| v[0] <= v[1]));
    assert_eq!(
        marks
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        4
    );
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn fields_reconstruct_the_observed_cache_bytes() {
    use crate::{DocumentTextFieldKind as Kind, JtdField, JtdFieldEdit};
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    let raw = std::fs::read(root.join("fields-bookmark-link.jtd")).unwrap();
    let native = parse_document(&raw).unwrap();
    let data = crate::document_text_raw_stream(&native).unwrap();
    let mut n = 0;
    for field in native.text_field_candidates() {
        let kind = match field.kind() {
            Kind::Hyperlink => JtdField::Hyperlink(field.argument()),
            Kind::PageNumber => JtdField::PageNumber,
            Kind::PrintingDate => continue,
        };
        let start = field.record_span().unit_start();
        let end = field.cache_end_unit();
        let make = JtdFieldEdit {
            unit_start: 16,
            expected: field.cached_value(),
            field: Some(kind),
            previous: None,
        };
        let empty = Document::create_plain_jtd(make.expected, LIMIT).unwrap();
        let write = parse_document(&empty)
            .unwrap()
            .prepare_original_fields(&[make], LIMIT)
            .unwrap();
        let saved = parse_document(&write).unwrap();
        let found = saved.text_field_candidates();
        let [saved_field] = found.as_slice() else {
            panic!("missing field");
        };
        let generated = crate::document_text_raw_stream(&saved).unwrap();
        assert_eq!(end - start, saved_field.cache_end_unit() - 16);
        assert_eq!(
            &generated[32..2 * saved_field.cache_end_unit()],
            &data[2 * start..2 * end]
        );
        let edit = JtdFieldEdit {
            unit_start: field.value_span().unit_start(),
            expected: field.cached_value(),
            field: None,
            previous: Some(kind),
        };
        let changed = native.prepare_original_fields(&[edit], LIMIT);
        if field.kind() == Kind::Hyperlink {
            // A property on the producer's hidden hyperlink frame cannot
            // be discarded when removing that frame.
            assert!(matches!(
                changed,
                Err(Error::Unsupported(
                    "unknown property inside removed control"
                ))
            ));
            n += 1;
            continue;
        }
        let copy = changed.unwrap();
        let restored = parse_document(&copy)
            .unwrap()
            .prepare_original_fields(
                &[JtdFieldEdit {
                    unit_start: start,
                    ..make
                }],
                LIMIT,
            )
            .unwrap();
        let restored = parse_document(&restored).unwrap();
        assert_eq!(crate::document_text_raw_stream(&restored).unwrap(), data);
        n += 1;
    }
    assert_eq!(n, 2);
}
