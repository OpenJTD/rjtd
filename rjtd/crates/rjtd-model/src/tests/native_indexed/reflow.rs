//! Generated named and QLST controls for the two missing-mark cases.
use super::shared::{group, named, plan};
use super::*;

fn reparse_body(bytes: &[u8], line: Option<&[u8]>, page: Option<&[u8]>) -> Document {
    let mut view = super::super::native_vertical::view(false, false);
    let gap = view.len() - 9;
    view[gap..].copy_from_slice(&[2, 2, 0x58, 0, 4, 0, 0, 0, 8]);
    let mut streams = vec![
        (DOCUMENT_TEXT_PATH, bytes),
        (DOCUMENT_VIEW_STYLES_PATH, &view),
    ];
    if let Some(line) = line {
        streams.push((LINE_MARK_PATH, line));
    }
    if let Some(page) = page {
        streams.push((PAGE_MARK_PATH, page));
    }
    parse_document(&cfb_with_streams(&streams)).unwrap()
}

#[test]
fn checked_rows_and_unmarked_bodies_agree_at_the_reading_boundary() {
    for (reading, expected) in [
        ("", [40, 40, 1]),
        ("よみがなを", [39, 40, 2]),
        ("よみがなをなが", [37, 38, 6]),
    ] {
        let mut words = vec![0x3042; 37];
        if reading.is_empty() {
            words.extend("漢字".encode_utf16());
        } else {
            words.extend(group(3, 0x82, reading));
        }
        words.extend([0x3044; 42]);
        let mut rows = [
            (expected[0] as u16, 3),
            (expected[1] as u16, 0),
            (expected[2] as u16 + 1, 0),
        ];
        let base_row = usize::from(expected[0] == 37);
        if !reading.is_empty() {
            rows[base_row].0 += (words.len() - 81) as u16;
            rows[base_row].1 |= 0x1000;
        }
        for bytes in [named(&words), indexed(&words, words.len() - 17)] {
            let saved = with_marks(&bytes, 81, &rows, 40, |_, _| {});
            let line = raw_stream_bytes(&saved, LINE_MARK_PATH).unwrap();
            for marks in [Some(line), None] {
                let doc = reparse_body(&bytes, marks, None);
                assert_eq!(plan(&doc).is_some(), marks.is_some());
                let layout = page_layout_with_source_margins(&doc, page_layout_from_document(&doc));
                let shape = page_construction_shape(&doc, layout, WritingMode::Horizontal).unwrap();
                assert_eq!((shape.pages, shape.lines), (1, 3));
                assert!(matches!(
                    DocumentCore::from_document_with_limits(
                        doc.clone(),
                        ParseLimits::DEFAULT.with_max_page_lines(2)
                    ),
                    Err(Error::ResourceLimit { .. })
                ));
                let core = DocumentCore::from_document(doc);
                let lines = core.page_text_lines(0).unwrap();
                assert_eq!(
                    lines
                        .iter()
                        .map(|l| l.char_end() - l.char_start())
                        .collect::<Vec<_>>(),
                    expected
                );
                assert!(lines[base_row].text().contains("漢字"));
                for (i, row) in lines.iter().enumerate() {
                    assert_eq!(row.native_line_mark_index, marks.map(|_| i));
                    assert_eq!(row.indexed_top_mm100, Some(i as u32 * 592));
                }
                let layer = core.get_page_layer_tree(0).unwrap();
                let diag = core.saved_pagination_diagnostic();
                assert_eq!(layer.contains("lineMarkRecordIndex"), marks.is_some());
                if marks.is_some() {
                    assert!(diag.contains("profile=horizontal-0915-estimated-pages"));
                    assert!(layer.contains("horizontal-line-mark-estimated-pages"));
                } else {
                    assert!(diag.contains("reason=missing-line-mark"));
                    assert!(layer.contains("horizontal-reflow-candidate"));
                }
                assert!(layer.contains("\"geometryDecoded\":false"));
                assert_eq!(
                    layer.matches("\"rubyText\"").count(),
                    usize::from(!reading.is_empty())
                );
                if !reading.is_empty() {
                    assert_eq!(
                        core.render_page_svg(0)
                            .unwrap()
                            .matches(&format!(">{reading}</text>"))
                            .count(),
                        1
                    );
                }
            }
        }
    }
}

#[test]
fn a_missing_page_mark_preserves_uneven_rows_and_explicit_page_starts() {
    let words = [0x3042; 9];
    for bytes in [named(&words), indexed(&words, 5)] {
        let saved = with_marks(&bytes, 9, &[(3, 3), (4, 0), (3, 1)], 2, |_, _| {});
        let line = raw_stream_bytes(&saved, LINE_MARK_PATH).unwrap();
        let core = DocumentCore::from_document(reparse_body(&bytes, Some(line), None));
        assert_eq!(core.page_count(), 2);
        assert_eq!(core.page_text_lines(0).unwrap()[0].char_end(), 3);
        assert_eq!(core.page_text_lines(0).unwrap()[1].char_end(), 7);
        let second = &core.page_text_lines(1).unwrap()[0];
        assert_eq!(second.char_start(), 7);
        assert_eq!(second.indexed_top_mm100, Some(0));
        let bad = reparse_body(&bytes, Some(line), Some(&[1, 2]));
        assert!(plan(&bad).is_none());
        let core = DocumentCore::from_document(bad);
        assert!(
            core.saved_pagination_diagnostic()
                .contains("status=rejected")
        );
        assert!(
            !core
                .get_page_layer_tree(0)
                .unwrap()
                .contains("lineMarkRecordIndex")
        );
    }
}

#[test]
fn unmarked_bases_move_together_across_line_and_page_boundaries() {
    for prefix in [34, 38, 39, 40 * 40 - 1] {
        let mut words = vec![0x3042; prefix];
        words.extend(group(3, 0x82, "かんじ"));
        let doc = reparse_body(&named(&words), None, None);
        let layout = page_layout_with_source_margins(&doc, page_layout_from_document(&doc));
        let shape = page_construction_shape(&doc, layout, WritingMode::Horizontal).unwrap();
        let expected = match prefix {
            34 | 38 => (1, 1),
            39 => (1, 2),
            _ => (2, 41),
        };
        assert_eq!((shape.pages, shape.lines), expected);
        if shape.pages == 2 {
            assert!(matches!(
                DocumentCore::from_document_with_limits(
                    doc.clone(),
                    ParseLimits::DEFAULT.with_max_pages(1)
                ),
                Err(Error::ResourceLimit { .. })
            ));
        }
        let core = DocumentCore::from_document(doc);
        let page = (shape.pages - 1) as u32;
        let lines = core.page_text_lines(page).unwrap();
        let last = lines.last().unwrap();
        assert!(last.text().ends_with("漢字"));
        assert_eq!(last.char_end(), prefix + 2);
        if prefix >= 39 {
            assert_eq!(last.char_start(), prefix);
        }
        assert_eq!(
            core.render_page_svg(page)
                .unwrap()
                .matches(">かんじ</text>")
                .count(),
            1
        );
    }
}

#[test]
fn reflow_uses_mixed_advances_and_keeps_adjacent_groups_distinct() {
    for (suffix, moved) in [
        ("ｶﾞ", false),
        ("ｶﾞA", true),
        ("𠮷\u{e0100}", false),
        ("𠮷\u{e0100}ｱ", true),
    ] {
        let prefix = "あ".repeat(37) + suffix;
        let mut words: Vec<_> = prefix.encode_utf16().collect();
        words.extend(group(3, 0x82, "よみがなを"));
        words.extend(group(3, 0x82, "かんじ"));
        let doc = reparse_body(&named(&words), None, None);
        let core = DocumentCore::from_document(doc);
        let lines = core.page_text_lines(0).unwrap();
        assert_eq!(lines.len(), 2, "{suffix}");
        assert_eq!(
            lines[0].char_end(),
            prefix.chars().count() + if moved { 0 } else { 2 },
            "{suffix}"
        );
        assert_eq!(lines[1].text(), if moved { "漢字漢字" } else { "漢字" });
        assert_eq!(lines[0].fullwidth_row_continues, None);
        let layer = core.get_page_layer_tree(0).unwrap();
        assert_eq!(layer.matches("\"rubyText\"").count(), 2);
        assert!(layer.contains("horizontal-reflow-candidate"));
    }
}

#[test]
fn exact_cell_counts_use_source_units_for_saved_and_recomputed_rows() {
    // In particular, 150 mm / 3.75 mm is exactly 40 cells even after
    // converting the source dimensions to CSS pixels and back.
    for (size, columns) in [(375u16, 40), (376, 39), (494, 30), (600, 25)] {
        let mut bytes = named(&[0x3042; 81]);
        bytes.truncate(32 + 81 * 2);
        bytes.extend([0xfe, 2, 2]);
        bytes.extend(size.to_be_bytes());
        bytes.extend([0xff, 0, 0]);
        bytes.extend(80_u32.to_be_bytes());
        bytes.push(0xff);
        let mut rows = [0u16; 81]
            .chunks(columns)
            .map(|row| (row.len() as u16, 0))
            .collect::<Vec<_>>();
        rows[0].1 = 3;
        rows.last_mut().unwrap().0 += 1;
        for doc in [
            with_marks(&bytes, 81, &rows, 40, |_, _| {}),
            reparse_body(&bytes, None, None),
        ] {
            let core = DocumentCore::from_document(doc);
            let lines = core.page_text_lines(0).unwrap();
            assert_eq!(lines[0].char_end(), columns, "size {size}");
            assert_eq!(lines[0].fullwidth_row_continues, Some(true));
            assert_eq!(lines[1].char_end(), 2 * columns);
            assert_eq!(
                lines[1].indexed_top_mm100,
                Some(592 + u32::from(size) - 370)
            );
        }
    }
}

#[test]
fn an_oversized_reading_keeps_its_base_and_an_oversized_base_preserves_its_reading() {
    for (length, reading) in [(2, "あ".repeat(90)), (41, "い".repeat(40) + "う")] {
        let mut words = group(3, 0x82, &reading);
        words.splice(19..21, vec![0x6f22; length]);
        let doc = reparse_body(&named(&words), None, None);
        let core = DocumentCore::from_document(doc);
        let lines = core.page_text_lines(0).unwrap();
        assert_eq!(lines.len(), length.div_ceil(40));
        assert_eq!(lines[0].char_end(), length.min(40));
        assert!(lines.iter().all(|l| l.indexed_top_mm100.is_some()));
        let collected = lines
            .iter()
            .flat_map(|line| page_text_line_fragments(&core.document, line))
            .filter_map(|f| f.ruby_annotation.map(|r| r.text))
            .collect::<String>();
        assert_eq!(collected, reading);
    }
}

#[test]
fn mixed_sizes_move_a_group_only_when_the_extra_width_requires_it() {
    let mut words = vec![0x3042; 38];
    words.extend(group(3, 0x82, "かんじ"));
    for enlarged in [1, 2] {
        let mut bytes = named(&words);
        bytes.truncate(32 + words.len() * 2);
        // One 5 mm character still fits. Two take this row past 150 mm.
        bytes.extend([0xfe, 2, 2, 1, 244, 0xff, 0]);
        if enlarged > 1 {
            bytes.push(0);
            bytes.extend((enlarged - 1_u32).to_be_bytes());
        }
        bytes.extend([0xfe, 2, 2, 0, 0, 0xff, 0, 0]);
        bytes.extend((words.len() as u32 - enlarged - 1).to_be_bytes());
        bytes.push(0xff);
        let core = DocumentCore::from_document(reparse_body(&bytes, None, None));
        let lines = core.page_text_lines(0).unwrap();
        assert_eq!(lines.len(), enlarged as usize);
        assert_eq!(lines[0].fullwidth_row_continues, None);
        assert!(lines.last().unwrap().text().ends_with("漢字"));
        if enlarged == 2 {
            assert_eq!(lines[1].indexed_top_mm100, Some(592 + 130));
            assert_eq!(lines[1].char_start(), 38);
        }
    }
}

#[test]
fn the_body_height_bounds_both_estimates_across_indexed_parts() {
    let words = vec![0x3042; 60_000];
    let bytes = indexed(&words, 16384);
    let mut rows = vec![(40, 0); 1500];
    rows[0].1 = 3;
    rows[1499].0 += 1;
    let saved = with_marks(&bytes, words.len(), &rows, 1500, |_, _| {});
    for marks in [raw_stream_bytes(&saved, LINE_MARK_PATH), None] {
        let doc = reparse_body(&bytes, marks, None);
        let layout = page_layout_with_source_margins(&doc, page_layout_from_document(&doc));
        let shape = page_construction_shape(&doc, layout, WritingMode::Horizontal).unwrap();
        assert_eq!((shape.pages, shape.lines), (38, 1500));
        let core = DocumentCore::from_document(doc);
        assert_eq!(core.page_count(), 38);
        let last = core.page_text_lines(37).unwrap();
        assert_eq!(last.len(), 20);
        assert_eq!(last[0].indexed_top_mm100, Some(0));
        assert_eq!(last[19].native_line_mark_index, marks.map(|_| 1499));
        assert_eq!(last[19].char_end(), words.len());
    }
}

#[test]
fn an_explicit_reading_size_remains_outside_both_profiles() {
    let words = group(3, 0x82, "かんじ");
    let mut bytes = named(&words);
    bytes.truncate(32 + words.len() * 2);
    let first_kana = words.iter().position(|&u| u == 0x304b).unwrap() as u32;
    bytes.push(0);
    bytes.extend(first_kana.to_be_bytes());
    bytes.extend([0xfe, 2, 2, 1, 244, 0xff, 0, 0]);
    bytes.extend((words.len() as u32 - first_kana - 1).to_be_bytes());
    bytes.push(0xff);
    let doc = with_marks(
        &bytes,
        2,
        &[(words.len() as u16 + 1, 0x1003)],
        40,
        |_, _| {},
    );
    let core = DocumentCore::from_document(doc);
    assert!(
        core.saved_pagination_diagnostic()
            .contains("reason=ruby-style")
    );
    for doc in [&core.document, &reparse_body(&bytes, None, None)] {
        let layout = page_layout_with_source_margins(doc, page_layout_from_document(doc));
        assert!(horizontal_reflow(doc, layout, WritingMode::Horizontal, None).is_none());
    }
}
