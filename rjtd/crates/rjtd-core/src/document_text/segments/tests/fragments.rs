//! Independent synthetic QLST allocations and token boundaries for #31–33.
use super::*;
use crate::document_text::{
    DocumentTextElement, DocumentTextMapSource, DocumentTextPayload, DocumentTextStyleResolver,
    parse_document_text,
};

fn verify_views(data: &[u8], expected: &str) {
    let payload = DocumentTextPayload::primary(data.to_vec()).unwrap();
    assert_eq!(payload.text(), expected);
    assert_eq!(payload.parsed_text(), &parse_document_text(data));
    assert_eq!(payload.parsed_text().plain_text(), expected);
    assert_eq!(
        payload
            .elements_with_source()
            .map(|(el, _)| el.visible_text())
            .collect::<String>(),
        expected
    );
    let map = payload.text_map();
    assert!(
        map.entries()
            .windows(2)
            .all(|pair| pair[0].unit_end() <= pair[1].unit_start())
    );
    for (element, source) in map.logical_entries() {
        let raw = match source {
            DocumentTextMapSource::Contiguous(e) => data[e.byte_start()..e.byte_end()].to_vec(),
            DocumentTextMapSource::Fragmented(spans) => {
                assert!(spans.len() >= 2);
                spans
                    .iter()
                    .flat_map(|s| &data[s.byte_start()..s.byte_end()])
                    .copied()
                    .collect()
            }
        };
        let words = raw
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_be_bytes)
            .collect::<Vec<_>>();
        match element {
            DocumentTextElement::TextRun(text) => {
                assert_eq!(String::from_utf16(&words).unwrap(), *text)
            }
            DocumentTextElement::ControlBoundary(c) => assert_eq!(words, [c.code()]),
            DocumentTextElement::InlineText(v) => {
                let end = words.len() - usize::from(v.is_terminated());
                assert_eq!(words[0], 29);
                if v.is_terminated() {
                    assert_eq!(words[end], 30);
                }
                assert_eq!(String::from_utf16(&words[1..end]).unwrap(), v.text());
            }
            DocumentTextElement::SkippedInlineText(v) => assert!(v.raw_bytes().ends_with(&raw)),
        }
    }
}

#[test]
fn reads_split_base_and_reading_once_with_exact_fragment_offsets() {
    let units = [
        65, 28, 1, 7, 0, 0, 3, 29, 0x6f22, 0x5b57, 30, 5, 0, 1, 31, 28, 1, 7, 0, 1, 0x82, 29,
        0x304b, 0x3093, 0x3058, 30, 5, 0, 1, 31, 66,
    ];
    for seam in 1..units.len() {
        let bytes = segmented(&units[..seam], &units[seam..]);
        verify_views(&bytes, "A漢字B");
        let map = map_document_text(&bytes);
        let bases: Vec<_> = map
            .logical_entries()
            .filter_map(|(el, source)| match el {
                DocumentTextElement::InlineText(v) => Some((v, source)),
                _ => None,
            })
            .collect();
        assert_eq!(bases.len(), 1);
        assert_eq!(bases[0].0.ruby_annotation_selector(), Some(0x82));
        if seam == 9 {
            let DocumentTextMapSource::Fragmented(spans) = bases[0].1 else {
                panic!("missing split base")
            };
            assert_eq!(
                spans,
                [
                    DocumentTextSourceSpan::new(17, 19),
                    DocumentTextSourceSpan::new(138, 140)
                ]
            );
        }
        assert!(map.logical_entries().any(
            |(e, _)| matches!(e, DocumentTextElement::SkippedInlineText(v) if v.text()=="かんじ")
        ));
    }
    // One inline value can span more than two parts.
    let data = indexed(&[&units[..8], &units[8..9], &units[9..10], &units[10..]], 3);
    verify_views(&data, "A漢字B");
    assert!(
        map_document_text(&data)
            .logical_entries()
            .any(|(e, source)| e.visible_text() == "漢字"
                && matches!(source, DocumentTextMapSource::Fragmented(s) if s.len()==4))
    );
}

#[test]
fn reports_an_unterminated_split_base_without_promoting_a_reading() {
    let bytes = segmented(&[28, 1, 7, 0, 0, 3, 29, 65], &[66, 31, 67]);
    verify_views(&bytes, "ABC");
    assert!(map_document_text(&bytes).logical_entries().any(|(el, source)| matches!(
        (el, source), (DocumentTextElement::InlineText(v), DocumentTextMapSource::Fragmented(_))
           if !v.is_terminated() && v.ruby_annotation_selector().is_none()
    )));
}

#[test]
fn reads_one_supplementary_scalar_across_parts_and_retains_lone_surrogates() {
    let words = [65, 0xd842, 0xdfb7, 66];
    for seam in 1..4 {
        verify_views(&segmented(&words[..seam], &words[seam..]), "A𠮷B");
    }
    let split = segmented(&words[..2], &words[2..]);
    let payload = DocumentTextPayload::primary(split).unwrap();
    assert!(
        payload
            .elements_with_source()
            .any(|(el, src)| el.visible_text() == "𠮷" && src.is_none())
    );
    assert!(payload.text_map().logical_entries().any(|(el, src)| {
        el.visible_text() == "𠮷"
            && matches!(src, DocumentTextMapSource::Fragmented(s)
          if s == [DocumentTextSourceSpan::new(11,12),DocumentTextSourceSpan::new(138,139)])
    }));
    for (left, right, malformed) in [
        (&[65, 0xd842][..], &[66][..], &[0xd842][..]),
        (&[65][..], &[0xdfb7, 66][..], &[0xdfb7][..]),
        (
            &[65, 0xd842][..],
            &[31, 0xdfb7, 66][..],
            &[0xd842, 0xdfb7][..],
        ),
    ] {
        let bytes = segmented(left, right);
        verify_views(&bytes, "AB");
        assert_eq!(
            map_document_text(&bytes)
                .entries()
                .iter()
                .filter_map(|e| e.code())
                .collect::<Vec<_>>(),
            malformed
        );
    }
}

const TABLE: usize = START + 5 * BLOCK;

fn permute(data: &mut [u8], order: [usize; 4]) {
    let original = data.to_vec();
    // Index at block 4. Each body directory entry has two storage references.
    for (i, at) in [44, 48, 72, 76].into_iter().enumerate() {
        let from = START + i * BLOCK;
        let to = START + order[i] * BLOCK;
        data[to..to + BLOCK].copy_from_slice(&original[from..from + BLOCK]);
        data[TABLE + at..TABLE + at + 4].copy_from_slice(&(order[i] as u32).to_be_bytes());
    }
}

#[test]
fn reads_disjoint_allocations_in_logical_order_without_style_or_padding() {
    let mut left = vec![65; 128];
    left.extend([66, 67]);
    let mut right = vec![68; 128];
    right.extend([69, 70]);
    let expected = format!("{}BC{}EF", "A".repeat(128), "D".repeat(128));
    let original = segmented(&left, &right);
    verify_views(&original, &expected);
    for order in [[0, 2, 1, 3], [2, 0, 3, 1], [3, 2, 1, 0], [1, 0, 3, 2]] {
        let mut data = original.clone();
        permute(&mut data, order);
        verify_views(&data, &expected);
        let spans = document_text_qlst_spans(&data).unwrap();
        assert_eq!(spans.len(), 4);
        for (i, span) in spans.iter().enumerate() {
            assert_eq!(span.byte_start(), START + order[i] * BLOCK);
            assert_eq!(
                span.byte_end() - span.byte_start(),
                if i % 2 == 0 { BLOCK } else { 4 }
            );
        }
        assert!(DocumentTextStyleResolver::from_qlst_bytes(&data).is_none());
    }
}

#[test]
fn reads_a_split_scalar_even_when_storage_order_is_reversed() {
    let mut left = vec![65; 127];
    left.extend([0xd842, 0xdfb7, 66]);
    let mut data = segmented(&left, &[67; 130]);
    permute(&mut data, [3, 0, 2, 1]);
    verify_views(&data, &format!("{}𠮷B{}", "A".repeat(127), "C".repeat(130)));
}

#[test]
fn rejects_missing_duplicate_and_out_of_bounds_storage_before_marker_recovery() {
    let mut data = segmented(&[65; 130], &[66; 130]);
    permute(&mut data, [0, 2, 1, 3]);
    // Every synthetic part has 001f 'X' in its tail. No salvage from that
    // marker is permitted when an anchored index has an invalid allocation.
    let mut missing = data.clone();
    missing.drain(TABLE + 48..TABLE + 52);
    let mut duplicate = data.clone();
    duplicate[TABLE + 48..TABLE + 52].copy_from_slice(&1u32.to_be_bytes());
    // A bijective table can still put the index in the wrong place.
    let mut displaced = data.clone();
    displaced[TABLE + 20..TABLE + 24].copy_from_slice(&2u32.to_be_bytes());
    displaced[TABLE + 48..TABLE + 52].copy_from_slice(&4u32.to_be_bytes());
    let mut outside = data;
    outside[TABLE + 48..TABLE + 52].copy_from_slice(&5u32.to_be_bytes());
    for bad in [missing, duplicate, outside, displaced] {
        assert!(document_text_qlst_spans(&bad).is_none());
        assert!(map_document_text(&bad).invalid_qlst_allocation());
        assert!(extract_document_text(&bad).is_empty());
        assert!(DocumentTextPayload::primary(bad).is_err());
    }
}

#[test]
fn rewriting_disjoint_literal_blocks_uses_physical_targets_and_keeps_local_styles() {
    use crate::document_text::{DocumentTextEdit, rewrite_document_text};
    let mut original = segmented(&[65; 130], &[66; 130]);
    for at in [START + 260, START + 2 * BLOCK + 260] {
        original[at..at + 6].copy_from_slice(&[0, 0, 0, 0, 130, 88]);
    }
    let limit = 65536;
    for order in [
        [0, 2, 1, 3],
        [2, 0, 3, 1],
        [3, 2, 1, 0],
        [1, 0, 3, 2],
        [2, 3, 0, 1],
    ] {
        let mut data = original.clone();
        permute(&mut data, order);
        let at = |i: usize| (START + order[i] * BLOCK) / 2;
        let long = "大阪😀".repeat(40);
        let mut edits = [
            DocumentTextEdit {
                unit_start: at(1),
                expected: "AA",
                replacement: &long,
            },
            DocumentTextEdit {
                unit_start: at(2) + 1,
                expected: "BBB",
                replacement: "終",
            },
        ];
        edits.sort_by_key(|e| e.unit_start);
        let saved = rewrite_document_text(&data, &edits, limit)
            .unwrap()
            .into_bytes();
        verify_views(
            &saved,
            &format!("{}{long}B終{}", "A".repeat(128), "B".repeat(126)),
        );
        let parts = qlst_parts(&saved).unwrap();
        assert_eq!(parts.len(), 2);
        for (s, end) in &parts {
            let count = (s.unit_end() - s.unit_start()) as u32;
            let mut expected = vec![0];
            expected.extend(count.to_be_bytes());
            expected.push(88);
            assert_eq!(&saved[s.byte_end()..*end], expected);
        }
        let restored = rewrite_document_text(
            &saved,
            &[
                DocumentTextEdit {
                    unit_start: parts[0].0.unit_start() + 128,
                    expected: &long,
                    replacement: "AA",
                },
                DocumentTextEdit {
                    unit_start: parts[1].0.unit_start() + 1,
                    expected: "終",
                    replacement: "BBB",
                },
            ],
            limit,
        )
        .unwrap();
        assert_eq!(restored.bytes(), original);
        assert_eq!(
            rewrite_document_text(&data, &[], limit).unwrap().bytes(),
            data
        );
    }
}

#[test]
fn refuses_ambiguous_fragmented_edits_and_non_text_frames() {
    use crate::document_text::{DocumentTextEdit, rewrite_document_text};
    let with_styles = |left: &[u16]| {
        let mut data = segmented(left, &[66; 130]);
        for at in [START + 260, START + 2 * BLOCK + 260] {
            data[at..at + 6].copy_from_slice(&[0, 0, 0, 0, 130, 88]);
        }
        permute(&mut data, [0, 2, 1, 3]);
        data
    };
    let data = with_styles(&[65; 130]);
    for (unit_start, expected) in [(137, "AA"), (138, ""), (269, ""), (12, "B")] {
        let edit = DocumentTextEdit {
            unit_start,
            expected,
            replacement: "新",
        };
        assert!(
            rewrite_document_text(&data, &[edit], 65536).is_err(),
            "{unit_start}"
        );
    }
    let mut opaque = vec![65; 130];
    opaque[4..11].copy_from_slice(&[28, 32, 7, 7, 0, 32, 31]);
    let data = with_styles(&opaque);
    let edit = DocumentTextEdit {
        unit_start: 10,
        expected: "A",
        replacement: "B",
    };
    assert!(rewrite_document_text(&data, &[edit], 65536).is_err());
}
