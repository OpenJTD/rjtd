use super::*;
use crate::document_text::{extract_document_sheet_text, parse_document_text_style_section};

const LIMIT: usize = 1024 * 1024;
fn edit<'a>(unit_start: usize, expected: &'a str, replacement: &'a str) -> DocumentTextEdit<'a> {
    DocumentTextEdit {
        unit_start,
        expected,
        replacement,
    }
}
fn rewrite(data: &[u8], edits: &[DocumentTextEdit<'_>]) -> Vec<u8> {
    rewrite_document_text(data, edits, LIMIT)
        .unwrap()
        .into_bytes()
}

#[test]
fn inserts_deletes_and_rebases_supplementary_text_across_allocations() {
    let original = create_document_text("京都😀ABC", LIMIT).unwrap();
    let long = "한글".repeat(1100);
    let changed = rewrite(
        &original,
        &[
            edit(16, "", "東京\n"),
            edit(17, "都", ""),
            edit(20, "ABC", &long),
        ],
    );
    assert_eq!(
        extract_document_sheet_text(&changed).unwrap(),
        format!("東京\n京😀{long}")
    );
    assert!(changed.len() > 4096);
    let expected = format!("東京\n京😀{long}");
    let empty = rewrite(&changed, &[edit(16, &expected, "")]);
    assert_eq!(extract_document_sheet_text(&empty).unwrap(), "");
    let restored = rewrite(&empty, &[edit(16, "", "京都😀ABC")]);
    assert_eq!(extract_document_sheet_text(&restored).unwrap(), "京都😀ABC");
    assert_eq!(extract_document_sheet_text(&original).unwrap(), "京都😀ABC");
}

#[test]
fn preserves_style_events_and_shifts_later_properties() {
    let mut part: Vec<_> = encoded("ABCDF").collect();
    let bold = [0xfe, 20, 4, 0x84, 0, 0, 0, 0xff, 0];
    let off = [0xfe, 20, 4, 0x80, 0, 0, 0, 0xff, 0];
    part.extend(bold);
    styles::push_run(&mut part, 2).unwrap();
    part.extend(off);
    styles::push_run(&mut part, 1).unwrap();
    let data = storage::new_named(5, part, LIMIT).unwrap();
    let new = rewrite(&data, &[edit(17, "B", "東京😀")]);
    let section = parse_document_text_style_section(&new);
    assert!(!section.truncated());
    assert_eq!(section.content_unit_count(), 8);
    let super::super::DocumentTextStyleEvent::PropertyChange(c) = &section.events()[2] else {
        panic!("missing style")
    };
    assert_eq!(c.raw_bytes(), off);
    assert_eq!(c.source_span().unit_start(), 22);
    assert!(rewrite_document_text(&data, &[edit(18, "CD", "XYZ")], LIMIT).is_err());
    assert_eq!(rewrite(&new, &[edit(17, "東京😀", "B")]), data);
}

#[test]
fn rejects_stale_overlapping_split_control_truncated_and_over_budget_input() {
    let data = create_document_text("A😀BC", LIMIT).unwrap();
    for edits in [
        vec![edit(17, "z", "B")],
        vec![edit(18, "", "A")],
        vec![edit(usize::MAX, "", "abc")],
        vec![edit(16, "A😀", "x"), edit(17, "😀", "a")],
        vec![edit(17, "", "x"), edit(17, "", "y")],
        vec![edit(17, "😀", "\u{1c}")],
        vec![edit(15, "", "a")],
        vec![edit(22, "", "a")],
    ] {
        assert!(rewrite_document_text(&data, &edits, LIMIT).is_err());
    }
    for n in [8, 20, 31, 32, 33, 50, data.len() - 1] {
        assert!(rewrite_document_text(&data[..n], &[edit(16, "A", "abc")], LIMIT).is_err());
    }
    assert!(matches!(
        rewrite_document_text(&data, &[edit(16, "A", &"x".repeat(900))], data.len()),
        Err(Error::ResourceLimit { .. })
    ));
}

#[test]
fn rebases_literal_paragraph_breaks_and_preserves_the_line_sentinel() {
    let data = create_document_text("ABC", LIMIT).unwrap();
    let mut lines = vec![9, 21, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, 1];
    lines.extend([0, 4, 0, 3, 0xff, 0xfe, 0, 2]);
    let split = rewrite_document_text(&data, &[edit(17, "", "\n東京")], LIMIT).unwrap();
    let next = split.rebase_line_mark(&lines, LIMIT).unwrap();
    assert_eq!(&next[18..], &[0, 2, 0, 3, 0, 5, 0, 2, 0xff, 0xfe, 0, 2]);
    let merged = rewrite_document_text(split.bytes(), &[edit(17, "\n東京", "")], LIMIT).unwrap();
    assert_eq!(merged.rebase_line_mark(&next, LIMIT).unwrap(), lines);
    lines[19] = 5;
    assert!(split.rebase_line_mark(&lines, LIMIT).is_err());
}

#[test]
fn checks_legacy_line_resets_and_leaves_capacity_bytes_untouched() {
    let data = create_document_text("ABCDEF", LIMIT).unwrap();
    let changed = rewrite_document_text(&data, &[edit(16, "", "😀")], LIMIT).unwrap();
    let words = |values: &[u16]| {
        values
            .iter()
            .flat_map(|n| n.to_be_bytes())
            .collect::<Vec<_>>()
    };
    for version in [0x908, 0x909, 0x914] {
        let full = words(&[
            version, 0, 1, 0, 3, 0, 3, 0, 2, 2, 3, 5, 2, 0xfff8, 2, 0, 0, 0, 0,
        ]);
        assert_eq!(
            changed.rebase_line_mark(&full, LIMIT).unwrap(),
            words(&[
                version, 0, 1, 0, 3, 0, 3, 0, 2, 4, 3, 5, 2, 0xfff6, 2, 0, 0, 0, 0
            ])
        );
        let mut partial = words(&[
            version, 0, 1, 0, 4, 0, 3, 0, 1, 2, 3, 1, 2, 0xfffc, 1, 7, 2, 0xabcd, 0x1234,
        ]);
        assert_eq!(
            changed.rebase_line_mark(&partial, LIMIT).unwrap(),
            words(&[
                version, 0, 1, 0, 4, 0, 3, 0, 1, 4, 3, 1, 2, 0xfffa, 1, 9, 2, 0xabcd, 0x1234
            ])
        );
        partial[27] = 0xfb;
        assert!(changed.rebase_line_mark(&partial, LIMIT).is_err());
    }
}

#[test]
fn refuses_to_overwrite_unknown_padding_when_a_part_grows() {
    let mut original = create_document_text("A", LIMIT).unwrap();
    original[275] = 0x41;
    assert!(rewrite_document_text(&original, &[edit(16, "", "B")], LIMIT).is_err());
    assert_eq!(rewrite(&original, &[edit(16, "A", "B")])[275], 0x41);
}

#[test]
fn rejects_equal_length_edits_that_would_split_a_scalar_between_rows_or_styles() {
    let mut part: Vec<_> = encoded("ABC").collect();
    styles::push_run(&mut part, 1).unwrap();
    part.extend([0xfe, 20, 4, 0x84, 0, 0, 0, 0xff, 0]);
    styles::push_run(&mut part, 1).unwrap();
    let styled = storage::new_named(3, part, LIMIT).unwrap();
    let change = [edit(16, "AB", "😀")];
    assert!(rewrite_document_text(&styled, &change, LIMIT).is_err());
    let plain = create_document_text("ABC", LIMIT).unwrap();
    let next = rewrite_document_text(&plain, &change, LIMIT).unwrap();
    let lines: Vec<_> = [0x915u16, 0, 1, 0, 3, 0, 3, 0, 2, 1, 3, 3, 0, 0xfffb, 2]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
    assert!(next.rebase_line_mark(&lines, LIMIT).is_err());
}

#[test]
fn reindexes_automatic_page_starts_only_for_matching_page_ranges() {
    let data = create_document_text("A\nB\nC\nD", LIMIT).unwrap();
    let change = rewrite_document_text(&data, &[edit(16, "", "先\n")], LIMIT).unwrap();
    let lines: Vec<_> = [
        0x915u16, 0, 1, 0, 5, 0, 5, 0, 4, 2, 3, 2, 2, 2, 3, 2, 2, 0xfff7, 2,
    ]
    .into_iter()
    .flat_map(u16::to_be_bytes)
    .collect();
    let mut pages: Vec<_> = [3u32, 16, 2]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect();
    for i in 0..3 {
        let mut record = [0_u32; 21];
        record[..4].copy_from_slice(&[i, 0x10000, i * 2, i * 2 + 1]);
        pages.extend(record.into_iter().flat_map(u32::to_be_bytes));
    }
    let saved = change
        .rebase_line_mark_with_pages(&lines, Some(&pages), LIMIT)
        .unwrap();
    let marks = crate::layout_mark::line_mark::LineMarkDeltas::new(&saved);
    assert_eq!(
        marks.intervals().map(|r| r.flag_word).collect::<Vec<_>>(),
        [3, 2, 3, 2, 3]
    );
    assert!(change.rebase_line_mark(&lines, LIMIT).is_err());
    pages[12 + 84 + 11] = 3;
    assert!(
        change
            .rebase_line_mark_with_pages(&lines, Some(&pages), LIMIT)
            .is_err()
    );
}
