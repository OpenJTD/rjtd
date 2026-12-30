// The storage layout must not change the meaning of a saved row.
use super::*;

pub(super) fn named(units: &[u16]) -> Vec<u8> {
    let mut bytes = vec![0; 32];
    bytes[..8].copy_from_slice(b"SsmgV.01");
    bytes[20..28].copy_from_slice(b"TextV.01");
    bytes[28..32].copy_from_slice(&(units.len() as u32).to_be_bytes());
    bytes.extend(units.iter().flat_map(|w| w.to_be_bytes()));
    bytes.push(0);
    bytes.extend((units.len() as u32).to_be_bytes());
    bytes.push(0xff);
    bytes
}

pub(super) fn group(base: u16, selector: u16, reading: &str) -> Vec<u16> {
    let mut words = vec![0x1c, 0, 12, 0, 5, 0, 517, 512, 12, 0, 0, 0x1f];
    let mut pair = super::super::native_plain_pitch::ruby_pair(reading);
    pair[5] = base;
    pair[19] = selector;
    words.extend(pair);
    words
}

pub(super) fn plan(doc: &Document) -> Option<Vec<NativePageLinePlan>> {
    let layout = page_layout_with_source_margins(doc, page_layout_from_document(doc));
    native_page_line_plan(doc, layout, WritingMode::Horizontal)
}

#[test]
fn mixed_readings_keep_rows_without_forcing_a_grid_on_every_line() {
    let mut words = vec![0x3042; 40];
    let prefix = "2026 A ｱ◆…𠮷";
    words.extend(prefix.encode_utf16());
    words.extend(group(3, 0x82, "カンジー"));
    let second = (words.len() - 40) as u16;
    words.extend([0x3044; 6]);
    let rows = [(40, 3), (second, 0x1000), (7, 1)];
    for bytes in [named(&words), indexed(&words, 40 + second as usize)] {
        let doc = with_marks(
            &bytes,
            48 + prefix.encode_utf16().count(),
            &rows,
            2,
            |_, _| {},
        );
        assert!(plan(&doc).is_some());
        let core = DocumentCore::from_document(doc);
        assert_eq!(core.page_count(), 2);
        let lines = core.page_text_lines(0).unwrap();
        assert_eq!(lines[0].fullwidth_row_continues, Some(true));
        assert_eq!(lines[1].fullwidth_row_continues, None);
        assert_eq!(lines[1].text(), format!("{prefix}漢字"));
        assert_eq!(core.page_text_lines(1).unwrap()[0].text(), "い".repeat(6));
        let svg = core.render_page_svg(0).unwrap();
        assert_eq!(svg.matches(">カンジー</text>").count(), 1);
    }
}

#[test]
fn reset_wraps_count_only_visible_bases_and_paragraph_breaks() {
    for len in [32766, 32767, 32768, 65533, 65534, 65535, 65536] {
        let (prefix, count, pages) = if len <= 32768 {
            (255, 1024, 26)
        } else {
            (511, 2048, 52)
        };
        let last = len - prefix * 128;
        let mut visible = vec!["あ".repeat(127); prefix];
        visible.push("い".repeat(last));
        let mut words: Vec<u16> = visible.join("\n").encode_utf16().collect();
        let ruby = group(3, 0x82, "よみ");
        let extra = ruby.len() as u16 - 2;
        words.splice(2..4, ruby);
        let mut rows = vec![(40, 0); count];
        for (i, row) in rows.iter_mut().enumerate() {
            row.1 = 2 * u16::from(i % 4 == 0) + u16::from(i % 40 == 0);
            if i % 4 == 3 {
                row.0 = 8;
            }
        }
        rows[0] = (40 + extra, 0x1003);
        rows[count - 1].0 = (last - 120 + 1) as u16;
        for bytes in [named(&words), indexed(&words, 16_384)] {
            let doc = with_marks(&bytes, len, &rows, 40, |_, _| {});
            let core = DocumentCore::from_document(doc);
            assert_eq!(core.page_count(), pages, "units {len}");
            let sources = core.document.source_line_range_candidates().unwrap();
            assert_eq!(sources.len(), count);
            assert_eq!(sources[0].char_range(), (0, 40));
            assert_eq!(sources[count - 1].char_range(), (120, last));
            let lines = core.page_text_lines(0).unwrap();
            assert_eq!(lines[0].text(), format!("ああ漢字{}", "あ".repeat(36)));
            let tail = core.page_text_lines(pages - 1).unwrap();
            assert_eq!(tail.len(), count % 40);
            assert_eq!(tail.last().unwrap().text(), "い".repeat(last - 120));
            let bad = with_marks(&bytes, len, &rows, 40, |line, _| {
                let i = line.len() - 4;
                line[i] ^= 0x80;
            });
            assert!(plan(&bad).is_none());
        }
    }
}

#[test]
fn saved_rows_require_valid_ruby_pairs_and_preserve_alignment() {
    for (base, selector, anchor) in [(1, 0x80, "start"), (9, 0x88, "middle"), (0x11, 0x90, "end")] {
        for side in [0, 0x800] {
            let words = group(base, selector + side, "カンー");
            let rows = [(words.len() as u16 + 1, 0x1003)];
            for bytes in [named(&words), indexed(&words, words.len())] {
                let doc = with_marks(&bytes, 2, &rows, 40, |_, _| {});
                assert!(plan(&doc).is_some());
                let core = DocumentCore::from_document(doc);
                let svg = core.render_page_svg(0).unwrap();
                let reading = svg
                    .split("class=\"rjtd-ruby\"")
                    .nth(1)
                    .unwrap()
                    .split('>')
                    .next()
                    .unwrap();
                assert!(reading.contains(&format!("text-anchor=\"{anchor}\"")));
                assert!(!reading.contains("data-group-ruby-candidate"));
            }
        }
    }
    let mut broken = group(3, 0x80, "よみ");
    for case in 0..2 {
        if case == 1 {
            broken = group(3, 0x82, "よみ");
            broken[7] ^= 1;
        }
        for bytes in [named(&broken), indexed(&broken, broken.len())] {
            let doc = with_marks(
                &bytes,
                2,
                &[(broken.len() as u16 + 1, 0x1003)],
                40,
                |_, _| {},
            );
            assert!(plan(&doc).is_none());
        }
    }
}

#[test]
fn a_declared_page_must_cover_used_rows_but_can_omit_unused_capacity() {
    let words = [0x3042; 4];
    for bytes in [named(&words), indexed(&words, 3)] {
        // Three stored entries, only one of which contains actual rows.
        let doc = with_marks(&bytes, 4, &[(1, 3), (1, 0), (3, 0)], 1, |_, page| {
            page[11] = 1;
            page[12 + 15] = 39;
            page[12 + 84 + 11] = 40;
            page[12 + 84 + 15] = 40;
            page[12 + 168 + 11] = 80;
            page[12 + 168 + 15] = 80;
        });
        let core = DocumentCore::from_document(doc);
        assert_eq!(
            core.saved_pagination_diagnostic(),
            "saved-pagination\tstatus=accepted\tprofile=horizontal-0915\trows=3\tpages=1"
        );
        assert_eq!(core.page_count(), 1);
        let bad = with_marks(&bytes, 4, &[(1, 3), (1, 1), (3, 1)], 1, |_, page| {
            page[11] = 1
        });
        assert!(plan(&bad).is_none());
    }
}

#[test]
fn a_final_terminator_can_occupy_its_own_continuation_row() {
    let words = [0x3042; 80];
    for bytes in [named(&words), indexed(&words, 40)] {
        let make = |flags| with_marks(&bytes, 80, &[(40, 3), (40, 0), (1, flags)], 40, |_, _| {});
        let doc = make(0);
        let rows = doc.source_line_range_candidates().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2].paragraph_index(), None);
        let core = DocumentCore::from_document(doc);
        let lines = core.page_text_lines(0).unwrap();
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|line| line.text() == "あ".repeat(40)));
        assert!(plan(&make(1)).is_none());
    }
}

#[test]
fn invalid_marks_report_the_same_reason_in_both_storage_forms() {
    let words: Vec<_> = "𠮷abc".encode_utf16().collect();
    for bytes in [named(&words), indexed(&words, 3)] {
        let reason = |change: fn(&mut [u8], &mut [u8]), expected: &str| {
            let doc = with_marks(&bytes, 5, &[(2, 3), (4, 1)], 1, change);
            assert!(plan(&doc).is_none());
            let core = DocumentCore::from_document(doc);
            assert_eq!(
                core.saved_pagination_diagnostic(),
                format!("saved-pagination\tstatus=rejected\treason={expected}")
            );
        };
        reason(|l, _| l[13] ^= 1, "line-counts");
        reason(|l, _| l[26] = 0, "terminal-reset\trecord=2");
        reason(|l, _| l[19] = 3, "line-coverage");
        reason(
            |l, _| {
                l[19] = 1;
                l[23] = 5;
            },
            "character-boundary\trecord=0",
        );
        reason(|l, _| l[25] = 3, "paragraph-breaks");
        reason(|l, _| l[25] = 0, "page-flag\trecord=1");
        reason(|_, p| p[12 + 84 + 11] = 0, "page-range\trecord=0");
        reason(|_, p| p[12 + 43] ^= 1, "page-pitch\trecord=0");
    }
}

#[test]
fn only_an_exact_footer_may_share_an_opaque_span_with_part_padding() {
    let mut words = group(3, 0x82, "かんじ");
    let chunk = words.len();
    words.extend([0x3042; 4]);
    let rows = [(chunk as u16, 0x1003), (5, 0)];
    let build = |words: &[u16], chunk| with_marks(&indexed(words, chunk), 6, &rows, 40, |_, _| {});
    assert!(plan(&build(&words, chunk)).is_some());
    assert!(plan(&build(&words, chunk - 1)).is_none());
    words[chunk - 2] ^= 1;
    assert!(plan(&build(&words, chunk)).is_none());
}

#[test]
fn proportional_rows_cannot_establish_a_grid_for_other_rows() {
    for (text, rows) in [
        (format!("{}あいうえ", "A".repeat(40)), vec![(40, 3), (5, 0)]),
        (
            format!("{}{}あいうえ", "あ".repeat(39), "B".repeat(39)),
            vec![(39, 3), (39, 0), (5, 0)],
        ),
    ] {
        let words: Vec<_> = text.encode_utf16().collect();
        for bytes in [named(&words), indexed(&words, 20)] {
            let doc = with_marks(&bytes, words.len(), &rows, 40, |_, _| {});
            let core = DocumentCore::from_document(doc);
            let lines = core.page_text_lines(0).unwrap();
            assert_eq!(lines.len(), rows.len());
            assert!(lines.iter().all(|l| l.native_line_mark_index.is_some()));
            assert!(lines.iter().all(|l| l.fullwidth_row_continues.is_none()));
        }
    }
}

#[test]
fn mixed_size_runs_change_only_their_own_grid_and_height() {
    let mut bytes = named(&[0x3042; 84]);
    bytes.truncate(32 + 84 * 2);
    // One 500/100 mm glyph surrounded by default-size text.
    bytes.extend([
        0, 0, 0, 0, 41, 0xfe, 2, 2, 1, 244, 0xff, 0, 0xfe, 2, 2, 0, 0, 0xff, 0, 0, 0, 0, 0, 41,
        0xff,
    ]);
    let doc = with_marks(&bytes, 84, &[(40, 3), (40, 0), (5, 0)], 40, |_, _| {});
    let core = DocumentCore::from_document(doc);
    let lines = core.page_text_lines(0).unwrap();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].fullwidth_row_continues, Some(true));
    assert_eq!(lines[1].fullwidth_row_continues, None);
    assert_eq!(lines[2].fullwidth_row_continues, Some(false));
    assert_eq!(lines[2].indexed_top_mm100, Some(592 * 2 + 130));
    assert!(
        core.render_page_svg(0)
            .unwrap()
            .contains("font-size=\"18.9\"")
    );
}

#[test]
fn mixed_row_reserves_the_wider_reading_and_respects_measured_advances() {
    let mut words = vec![65];
    words.extend(group(3, 0x82, "よみがなをなが"));
    words.push(66);
    let doc = with_marks(
        &named(&words),
        4,
        &[(words.len() as u16 + 1, 0x1003)],
        40,
        |_, _| {},
    );
    let font = document_default_font_size_px(&doc).unwrap();
    let core = DocumentCore::from_document(doc);
    let margin = core.page_layout().margin_left_px();
    let [a, base, b] = core.page_text_advance_targets(0).unwrap()[..] else {
        panic!("expected three fragments")
    };
    let svg = core
        .render_page_svg_with_text_widths(0, &BTreeMap::from([(a, 16.), (base, 20.), (b, 12.)]))
        .unwrap();
    let origins: Vec<f32> = svg
        .split("class=\"rjtd-text\" x=\"")
        .skip(1)
        .map(|s| s.split('"').next().unwrap().parse().unwrap())
        .collect();
    let reading = font * 3.5;
    assert_eq!(origins.len(), 3);
    for (actual, expected) in origins.iter().zip([
        margin,
        margin + 16. + (reading - 20.) / 2.,
        margin + 16. + reading,
    ]) {
        assert!((actual - expected).abs() < 0.1, "{actual} vs {expected}");
    }
    let wide = core
        .render_page_svg_with_text_widths(0, &BTreeMap::from([(a, 300.), (base, 35.), (b, 300.)]))
        .unwrap();
    assert!(wide.contains("data-saved-width-candidate"));
    assert_eq!(core.page_text_lines(0).unwrap()[0].text(), "A漢字B");
}

#[test]
fn repeated_uniform_rows_can_confirm_a_nondefault_type_size() {
    let make = |a: u16, b: u16| {
        let n = a + b + 4;
        let mut bytes = named(&vec![0x3042; n as usize]);
        bytes.truncate(32 + n as usize * 2);
        bytes.extend([0xfe, 2, 2, 1, 238, 0xff, 0, 0]);
        bytes.extend(u32::from(n - 1).to_be_bytes());
        bytes.push(0xff);
        let doc = with_marks(&bytes, n as usize, &[(a, 3), (b, 0), (5, 0)], 40, |_, _| {});
        DocumentCore::from_document(doc)
    };
    let core = make(29, 29);
    let lines = core.page_text_lines(0).unwrap();
    assert_eq!(lines[0].fullwidth_row_continues, Some(true));
    assert_eq!(lines[1].fullwidth_row_continues, Some(true));
    assert_eq!(lines[2].fullwidth_row_continues, Some(false));
    for other in [make(29, 26), make(20, 20)] {
        assert!(
            other
                .page_text_lines(0)
                .unwrap()
                .iter()
                .all(|l| l.fullwidth_row_continues.is_none())
        );
    }
}

#[test]
fn style_changes_cannot_split_a_surrogate_pair_or_a_ruby_base() {
    let make = |words: &[u16], split: u32, flags| {
        let mut data = named(words);
        data.truncate(32 + words.len() * 2);
        data.push(0);
        data.extend(split.to_be_bytes());
        data.extend([0xfe, 2, 2, 1, 238, 0xff, 0, 0]);
        data.extend((words.len() as u32 - split - 1).to_be_bytes());
        data.push(0xff);
        let doc = with_marks(&data, 2, &[(words.len() as u16 + 1, flags)], 40, |_, _| {});
        assert!(plan(&doc).is_none());
        DocumentCore::from_document(doc).saved_pagination_diagnostic()
    };
    let words = "𠮷".encode_utf16().collect::<Vec<_>>();
    assert!(make(&words, 1, 3).contains("reason=style-boundary"));
    assert!(make(&group(3, 0x82, "よみ"), 20, 0x1003).contains("reason=ruby-style"));
}

#[test]
fn a_final_lf_can_own_a_blank_row_on_the_next_page() {
    let words: Vec<_> = "あ\n".encode_utf16().collect();
    for bytes in [named(&words), indexed(&words, 1)] {
        let doc = with_marks(&bytes, 2, &[(2, 3), (1, 3)], 1, |_, _| {});
        let ranges = doc.source_line_range_candidates().unwrap();
        assert_eq!(ranges[1].char_range(), (0, 0));
        let core = DocumentCore::from_document(doc);
        assert_eq!(core.page_count(), 2);
        assert_eq!(core.page_text_lines(0).unwrap()[0].text(), "あ");
        let [blank] = core.page_text_lines(1).unwrap() else {
            panic!("expected exactly one saved blank row")
        };
        assert_eq!(blank.native_line_mark_index, Some(1));
        assert_eq!(blank.text(), "");
        let wrong = with_marks(&bytes, 2, &[(2, 3), (1, 1)], 1, |_, _| {});
        assert!(plan(&wrong).is_none());
    }
    // A phantom paragraph without an LF would also consume only the
    // terminator. The exact paragraph-boundary check must reject it.
    let words = [0x3042, 0x3044];
    for bytes in [named(&words), indexed(&words, 1)] {
        let doc = with_marks(&bytes, 2, &[(2, 3), (1, 3)], 1, |_, _| {});
        assert!(plan(&doc).is_none());
    }
}

#[test]
fn source_inspection_preserves_named_terminators_and_skips_index_padding() {
    let words = "A𠮷BC".encode_utf16().collect::<Vec<_>>();
    for (bytes, first, last) in [
        (named(&words), (16, 19), (19, 22)),
        (indexed(&words, 3), (10, 13), (138, 140)),
    ] {
        let doc = with_marks(&bytes, 5, &[(3, 3), (3, 0)], 40, |_, _| {});
        let ranges = doc.source_line_range_candidates().unwrap();
        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0].source_unit_range(), first);
        assert_eq!(ranges[1].source_unit_range(), last);
        assert_eq!(ranges[0].char_range(), (0, 2));
        assert_eq!(ranges[1].char_range(), (2, 4));
    }
}

#[test]
fn saved_rows_keep_a_ruby_group_across_ordered_part_boundaries() {
    let mut words = vec![0x3042; 40];
    let ruby = group(3, 0x82, "かんじ");
    words.extend(&ruby);
    words.extend([0x3044; 4]);
    let rows = [(40, 3), (ruby.len() as u16 + 5, 0x1000)];
    for seam in [10, 15, 18, 20, ruby.len() - 6] {
        let bytes = indexed(&words, 40 + seam);
        let doc = with_marks(&bytes, 46, &rows, 40, |_, _| {});
        let ranges = doc.source_line_range_candidates().unwrap();
        assert_eq!(ranges[1].char_range(), (40, 46));
        assert_eq!(ranges[1].source_unit_range().0, 50);
        assert!(ranges[1].source_unit_range().1 > 138);
        let core = DocumentCore::from_document(doc);
        let lines = core.page_text_lines(0).unwrap();
        assert_eq!(lines[1].text(), "漢字いいいい");
        assert_eq!(lines[1].native_line_mark_index, Some(1));
        let broken = with_marks(&bytes, 46, &rows, 40, |line, _| {
            line[19] += 1;
            line[23] -= 1;
        });
        assert!(plan(&broken).is_none());
    }
}

#[test]
fn a_split_scalar_can_cross_a_part_but_not_a_saved_line() {
    let words: Vec<_> = "あ𠮷いい".encode_utf16().collect();
    let bytes = indexed(&words, 2);
    let doc = with_marks(&bytes, 5, &[(3, 3), (3, 0)], 40, |_, _| {});
    let ranges = doc.source_line_range_candidates().unwrap();
    assert_eq!(ranges[0].char_range(), (0, 2));
    assert_eq!(ranges[0].source_unit_range(), (10, 139));
    assert_eq!(
        DocumentCore::from_document(doc).page_text_lines(0).unwrap()[0].text(),
        "あ𠮷"
    );
    let broken = with_marks(&bytes, 5, &[(2, 3), (4, 0)], 40, |_, _| {});
    assert!(plan(&broken).is_none());
}

#[test]
fn interior_header_value_requires_matching_page_and_line_evidence() {
    let words = [0x3042; 6];
    let rows = [(2, 3), (2, 0), (3, 1)];
    for bytes in [named(&words), indexed(&words, 3)] {
        for value in [0, 1, 2, 3, 5] {
            let doc = with_marks(&bytes, 6, &rows, 2, |line, _| line[13] = value);
            assert_eq!(plan(&doc).is_some(), value == 2 && bytes != named(&words));
        }
    }
    let bytes = indexed(&words, 3);
    let bad = with_marks(&bytes, 6, &rows, 2, |line, page| {
        line[13] = 2;
        page[12 + 84 + 11] = 1;
    });
    assert!(bad.source_line_range_candidates().is_none());
    let bad = with_marks(&bytes, 6, &rows, 2, |line, _| {
        line[13] = 2;
        line[29] = 0;
    });
    assert!(bad.source_line_range_candidates().is_none());
}
