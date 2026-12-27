use super::support::cfb_with_streams;
use crate::*;

// Each part has an independent style extent and block padding. The line
// deltas are relative to the text, not the directory or the padded stream.
fn indexed(units: &[u16], chunk: usize) -> Vec<u8> {
    let mut data = b"SsmgV.01".to_vec();
    let n = units.len().div_ceil(chunk) as u32;
    let mut index = b"QLSTV.01".to_vec();
    index.extend(n.to_be_bytes());
    let mut directory = Vec::new();
    data.extend([n + 1, 256, 0].into_iter().flat_map(u32::to_be_bytes));
    let mut next = 0;
    for (i, part) in units.chunks(chunk).enumerate() {
        let id = i as u32 + 1;
        let size = part.len() as u32;
        index.extend([size, id].into_iter().flat_map(u32::to_be_bytes));
        data.extend(part.iter().flat_map(|u| u.to_be_bytes()));
        data.push(0);
        data.extend(size.to_be_bytes());
        let len = size * 2 + 5;
        let blocks = len.div_ceil(256);
        directory.extend([id, 0, len, blocks, blocks]);
        directory.extend(next..next + blocks);
        next += blocks;
        data.resize(20 + 256 * next as usize, 0);
    }
    index.extend((n - 1).to_be_bytes());
    assert!(index.len() <= 256);
    data[16..20].copy_from_slice(&(next + 1).to_be_bytes());
    data.extend(&index);
    data.resize(20 + 256 * (next as usize + 1), 0);
    data.extend(
        [0, 0, index.len() as u32, 1, 1, next]
            .into_iter()
            .chain(directory)
            .chain([0])
            .flat_map(u32::to_be_bytes),
    );
    data
}

fn fixture(
    units: &[u16],
    chunk: usize,
    rows: &[(u16, u16)],
    capacity: usize,
    change: impl FnOnce(&mut [u8], &mut [u8]),
) -> Document {
    let n = rows.len() as u16;
    let reset = 0xfffeu16.wrapping_sub(units.len() as u16);
    let mut line = [0x915, 0, 1, 0, n + 1, 0, n + 1, 0, n]
        .into_iter()
        .chain(rows.iter().flat_map(|&(d, f)| [d, f]))
        .chain([reset, 2])
        .flat_map(u16::to_be_bytes)
        .collect::<Vec<_>>();
    let last = (rows.len().div_ceil(capacity) - 1) as u32;
    let mut page = [last, 16, last]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect::<Vec<_>>();
    for idx in 0..=last {
        let mut words = [0u16; 42];
        words[1] = idx as u16;
        words[2] = 1;
        words[5] = idx as u16 * capacity as u16;
        words[7] = words[5] + capacity as u16 - 1;
        for i in [10, 13, 17, 18, 19] {
            words[i] = 370;
        }
        words[14] = 222;
        words[20..22].copy_from_slice(&[0xff, 592]);
        page.extend(words.into_iter().flat_map(u16::to_be_bytes));
    }
    change(&mut line, &mut page);
    parse_document(&cfb_with_streams(&[
        ("/DocumentText", &indexed(units, chunk)),
        ("/LineMark", &line),
        ("/PageMark", &page),
        (
            DOCUMENT_VIEW_STYLES_PATH,
            &super::native_vertical::view(false, false),
        ),
    ]))
    .unwrap()
}

#[test]
fn indexed_pages_follow_saved_lines_across_parts_and_ignore_the_positive_reset() {
    // All cases have 60,000 units. Vary the paragraph ends, part seams
    // and line lengths independently. The reset looks positive as i16.
    for (width, paragraph_breaks, chunk) in
        [(40, true, 20_000), (32, false, 16_381), (40, false, 16_381)]
    {
        let units = (0..60_000)
            .map(|i| {
                if paragraph_breaks && i % 128 == 127 {
                    10
                } else {
                    0x4e00 + (i % 19_001) as u16
                }
            })
            .collect::<Vec<_>>();
        let text = String::from_utf16(&units).unwrap();
        let mut expected = Vec::new();
        let mut rows = Vec::new();
        for paragraph in units.split(|&u| u == 10) {
            for (i, line) in paragraph.chunks(width).enumerate() {
                let flag = 2 * u16::from(i == 0) + u16::from(rows.len() % 40 == 0);
                let last = i + 1 == paragraph.len().div_ceil(width);
                rows.push((line.len() as u16 + u16::from(last), flag));
                expected.push(String::from_utf16(line).unwrap());
            }
        }
        let doc = fixture(&units, chunk, &rows, 40, |_, _| {});
        assert_eq!(doc.plain_text(), format!("{text}\n"));
        let layout = page_layout_with_source_margins(&doc, page_layout_from_document(&doc));
        let shape = page_construction_shape(&doc, layout, WritingMode::Horizontal).unwrap();
        assert_eq!(
            (shape.pages, shape.lines),
            (expected.len().div_ceil(40), expected.len())
        );
        let core = DocumentCore::from_document(doc);
        assert_eq!(core.page_count() as usize, shape.pages);
        for (i, chunk) in expected.chunks(40).enumerate() {
            let page = core.page_text_lines(i as u32).unwrap();
            assert!(
                page.iter()
                    .map(PageTextLine::text)
                    .eq(chunk.iter().map(String::as_str)),
                "page {i}, width {width}"
            );
        }
    }
}

#[test]
fn indexed_paragraphs_have_no_extra_blank_rows_and_preserve_physical_spans() {
    let units = "一二三四\n五六七八\n九十"
        .encode_utf16()
        .collect::<Vec<_>>();
    let doc = fixture(&units, 7, &[(5, 3), (5, 2), (3, 3)], 2, |_, _| {});
    for limit in [
        ParseLimits::DEFAULT.with_max_pages(1),
        ParseLimits::DEFAULT.with_max_page_lines(2),
    ] {
        assert!(matches!(
            DocumentCore::from_document_with_limits(doc.clone(), limit),
            Err(Error::ResourceLimit { .. })
        ));
    }
    let core = DocumentCore::from_document(doc);
    assert_eq!(core.page_count(), 2);
    let first = core.page_text_lines(0).unwrap();
    assert_eq!(first.len(), 2);
    assert_eq!(first[1].text(), "五六七八");
    assert_eq!(core.page_text_lines(1).unwrap()[0].text(), "九十");
    assert_eq!(first[1].indexed_top_mm100, Some(592));
    assert_eq!(
        core.page_text_lines(1).unwrap()[0].indexed_top_mm100,
        Some(0)
    );
    let fragments = page_text_line_fragments(&core.document, &first[1]);
    assert_eq!(fragments.len(), 2);
    assert_eq!(fragments[0].source_span.as_ref().unwrap().unit_start(), 15);
    assert_eq!(fragments[1].source_span.as_ref().unwrap().unit_start(), 138);
    assert!(
        core.get_page_layer_tree(0)
            .unwrap()
            .contains("\"lineMarkRecordIndex\":1")
    );
}

#[test]
fn indexed_blank_paragraph_and_a_row_ending_at_a_part_seam_survive() {
    let units = "あ\n\nい".encode_utf16().collect::<Vec<_>>();
    let doc = fixture(&units, 2, &[(2, 3), (1, 2), (2, 2)], 40, |_, _| {});
    let core = DocumentCore::from_document(doc);
    let lines = core.page_text_lines(0).unwrap();
    assert_eq!(
        lines.iter().map(PageTextLine::text).collect::<Vec<_>>(),
        ["あ", "", "い"]
    );
    assert_eq!(lines[2].native_line_mark_index, Some(2));
    let merged = fixture(&units, 2, &[(3, 3), (2, 2)], 40, |_, _| {});
    let layout = page_layout_with_source_margins(&merged, page_layout_from_document(&merged));
    assert!(native_page_line_plan(&merged, layout, WritingMode::Horizontal).is_none());
}

#[test]
fn indexed_group_preserves_saved_wrap_and_uses_the_visible_reset() {
    let mut units = vec![0x3042; 37];
    units.extend([0x1c, 0, 12, 0, 5, 0, 517, 512, 12, 0, 0, 0x1f]);
    units.extend(super::native_plain_pitch::ruby_pair("よみがなをなが"));
    units.extend([0x3044; 42]);
    let build = |rows: &[(u16, u16)]| {
        fixture(&units, 90, rows, 40, |line, _| {
            // 81 visible characters. Neither the reading nor the framing
            // contributes to this reset, but both occupy saved row units.
            line[30..32].copy_from_slice(&(-83i16).to_be_bytes());
        })
    };
    let doc = build(&[(37, 3), (81, 0x1000), (7, 0)]);
    let layout = page_layout_with_source_margins(&doc, page_layout_from_document(&doc));
    let core = DocumentCore::from_document(doc);
    let page = core.page_text_lines(0).unwrap();
    assert_eq!(
        page.iter()
            .map(|l| l.text().chars().count())
            .collect::<Vec<_>>(),
        [37, 38, 6]
    );
    assert!(page[1].text().starts_with("漢字"));
    assert_eq!(
        core.render_page_svg(0)
            .unwrap()
            .matches(">よみがなをなが</text>")
            .count(),
        1
    );
    let split = build(&[(57, 3), (61, 0x1000), (7, 0)]);
    assert!(native_page_line_plan(&split, layout, WritingMode::Horizontal).is_none());
}

#[test]
fn indexed_rows_reject_incomplete_coverage_conflicting_pages_and_stale_text() {
    let units = "あいうえおかきく".encode_utf16().collect::<Vec<_>>();
    let build = |change: fn(&mut [u8], &mut [u8])| fixture(&units, 5, &[(4, 3), (5, 1)], 1, change);
    let good = build(|_, _| {});
    let layout = page_layout_with_source_margins(&good, page_layout_from_document(&good));
    let plan = |doc: &Document| native_page_line_plan(doc, layout, WritingMode::Horizontal);
    assert!(plan(&good).is_some());
    let mut inserted = good.clone();
    inserted
        .blocks
        .insert(0, Block::Paragraph(Paragraph::new(Vec::new(), None)));
    assert!(
        plan(&inserted).is_none(),
        "a new empty paragraph invalidates the saved pages"
    );
    for invalid in [
        build(|line, _| line[23] = 4),
        build(|line, _| line[9] = 4),
        build(|line, _| line[25] = 0),
        build(|line, _| line[25] = 3),
        build(|line, _| line[25] = 5),
        build(|line, _| line[24] = 0x10),
        build(|line, _| line[27] ^= 1),
        build(|_, page| page[12 + 11] = 3),
        build(|_, page| page[12 + 84 + 11] = 0),
        build(|_, page| page[12 + 84 + 39] = 1),
    ] {
        assert!(plan(&invalid).is_none());
    }
    let mut edited = good;
    edited.blocks = Document::from_plain_text("changed").blocks;
    assert!(plan(&edited).is_none());
}
