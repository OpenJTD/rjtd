//! Synthetic records only. Native files and their visible text stay outside the suite.
use super::*;
use crate::*;

fn be(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn body(words: &[u16]) -> Vec<u8> {
    let mut data = vec![0; 32];
    data[..8].copy_from_slice(b"SsmgV.01");
    data[20..28].copy_from_slice(b"TextV.01");
    data[28..32].copy_from_slice(&(words.len() as u32).to_be_bytes());
    extend_units(&mut data, words);
    data
}

fn page_style() -> Vec<u8> {
    let mut bytes = vec![0; 20 + 4 * 256];
    bytes[..8].copy_from_slice(b"SsmgV.01");
    bytes[8..20].copy_from_slice(&be(&[0, 4, 0, 256, 0, 4]));
    let mut payload = be(&[2, 65, 0]);
    let mut margin = vec![0xfe, 0x80, 0];
    extend_units(&mut margin, &[1000; 4]);
    margin.resize(39, 0);
    let mut size = vec![0; PAGE_LAYOUT_STYLE_PAGE_SIZE_HEIGHT_OFFSET + 4];
    for (at, n) in [
        (PAGE_LAYOUT_STYLE_PAGE_SIZE_WIDTH_OFFSET, 12000u32),
        (PAGE_LAYOUT_STYLE_PAGE_SIZE_HEIGHT_OFFSET, 18000),
    ] {
        size[at..at + 4].copy_from_slice(&(n << 8).to_be_bytes());
    }
    for (id, sub) in [
        (0x4001, size),
        (0x4002, margin),
        (0x4006, vec![0, 0, 0xc1, 0, 0, 1, 144]),
    ] {
        extend_units(&mut payload, &[id, sub.len() as u16]);
        payload.extend(sub);
    }
    extend_units(&mut payload, &[65535, 0]);
    let mut record = be(&[0x4444, payload.len() as u16]);
    record.extend(payload);
    let n = record.len() as u32;
    for (index, block) in [
        (1, record),
        (2, be(&[1, 2, 65, 0, 0, 3])),
        (3, be(&[1, 2, 65, 0, 1])),
    ] {
        let at = 20 + index * 256;
        bytes[at..at + block.len()].copy_from_slice(&block);
    }
    for (id, len, block) in [(1, 12, 2), (2, 10, 3), (3, n, 1), (0xffff_fffe, 4, 0)] {
        for v in [id, 0, len, 1, 1, block] {
            bytes.extend(v.to_be_bytes());
        }
    }
    bytes.extend([0; 4]);
    bytes
}

fn table_doc(edit: impl FnOnce(&mut [u16], &mut [u16], &mut [u16])) -> Document {
    let plain = [
        28, 16, 20, 0, 23, 1, 0, 38, 5, 1, 0, 0, 0, 0, 65535, 0, 20, 0, 16, 31,
    ];
    let mut words = Vec::new();
    let mut line = vec![0x915, 0, 1, 0, 11, 0, 3, 0, 10];
    let mut row = |data: &[u16], flags| {
        line.extend([data.len() as u16, flags]);
        words.extend_from_slice(data);
    };
    row(&[28, 32, 12, 0, 16, 1, 0, 1, 12, 0, 32, 31, 10], 11);
    row(&[&plain[..], &[65, 10]].concat(), 2);
    row(&[&plain[..], &[12]].concat(), 0x82);
    row(&[&plain[..], &[66, 10]].concat(), 3);
    row(&[&plain[..], &[10]].concat(), 2);
    row(
        &[
            28, 16, 34, 0, 2, 3, 0, 50, 0, 23, 1, 0, 38, 5, 1, 0, 0, 0, 0, 143, 7, 100, 0, 0, 8,
            67, 0, 30, 65535, 0, 34, 0, 16, 31, 28, 48, 12, 0, 0, 100, 255, 0, 12, 0, 48, 31, 67,
            10, 14,
        ],
        2,
    );
    for c in [68, 70] {
        row(
            &[
                28,
                16,
                32,
                0,
                2,
                3,
                0,
                50,
                0,
                143,
                15,
                100,
                0,
                0,
                27,
                0,
                8,
                32,
                27,
                0,
                8,
                32,
                19,
                0,
                0,
                29,
                65535,
                0,
                32,
                0,
                16,
                31,
                28,
                48,
                12,
                0,
                2,
                34,
                0,
                0,
                12,
                0,
                48,
                31,
                c,
                28,
                48,
                12,
                0,
                36,
                68,
                0,
                0,
                12,
                0,
                48,
                31,
                c + 1,
                28,
                48,
                12,
                0,
                70,
                100,
                255,
                0,
                12,
                0,
                48,
                31,
                14,
            ],
            2,
        );
    }
    row(&[28, 32, 12, 0, 16, 0, 0, 0, 12, 0, 32, 31, 10], 10);
    line.extend([1, 3, (-(words.len() as i16) - 2) as u16, 2]);
    let mut page = vec![0, 3, 0, 16, 0, 2];
    for (i, flags, start, end, height) in [(0, 1, 0, 2, 450), (1, 5, 3, 8, 2250), (2, 1, 9, 30, 0)]
    {
        let mut mark = [0; 42];
        mark[..8].copy_from_slice(&[0, i, flags, if i == 2 { 0 } else { 256 }, 0, start, 0, end]);
        mark[10] = 450;
        mark[19] = 400;
        mark[26] = height;
        page.extend(mark);
    }
    edit(&mut words, &mut line, &mut page);
    parse_document(&cfb_with_streams(&[
        ("/DocumentText", &body(&words)),
        ("/LineMark", &be(&line)),
        ("/PageMark", &be(&page)),
        (
            "/PaperMark",
            &be(&[0, 3, 0, 12, 0, 2, 0, 0, 1, 16, 0, 1, 1, 0, 0, 2, 1, 0]),
        ),
        (PAGE_LAYOUT_STYLE_PATH, &page_style()),
    ]))
    .unwrap()
}

#[test]
fn section_break_keeps_source_blank_and_distinct_cells_with_no_summary_count() {
    let doc = table_doc(|_, _, _| {});
    assert_eq!(doc.metadata().saved_logical_page_count_candidate(), None);
    let core = DocumentCore::from_document(doc);
    assert!(core.recorded_layout.is_some());
    assert_eq!(core.page_count(), 2);
    assert_eq!(core.pages[0][0].text(), "A");
    assert!(core.recorded_table_cells(0).is_none());
    let cells = core.recorded_table_cells(1).unwrap();
    assert_eq!(
        cells
            .iter()
            .map(|c| (c.row_index, c.column_index, c.text.as_str()))
            .collect::<Vec<_>>(),
        [(0, 0, "D"), (0, 1, "E"), (1, 0, "F"), (1, 1, "G")]
    );
    assert_eq!(cells[0].bounds[1], cells[1].bounds[1]);
    assert!(cells[0].bounds[1] < cells[2].bounds[1]);
    assert_eq!(
        core.get_page_layer_tree(1)
            .unwrap()
            .matches(r#""projectionKind":"recordedTableCell""#)
            .count(),
        4
    );
    assert!(core.recorded_table_cells(usize::MAX).is_none());
    let lines = &core.pages[1];
    assert_eq!(
        lines.iter().map(|line| line.text()).collect::<Vec<_>>(),
        ["B", "C", "D", "E", "F", "G"]
    );
    let pos = |i: usize| lines[i].recorded_slot.unwrap().placement();
    assert_eq!(pos(2).y, pos(3).y);
    assert!(pos(2).x < pos(3).x);
    assert!(((pos(1).y - pos(0).y) - 2. * (pos(4).y - pos(2).y)).abs() < 0.001);
    assert_eq!(
        core.get_page_layer_tree(1)
            .unwrap()
            .matches(r#""type":"textRun""#)
            .count(),
        6
    );
    assert_eq!(
        core.render_page_svg(1).unwrap().matches("<text ").count(),
        6
    );
    assert!(core.sheet_panels().is_none());
}

#[test]
fn conflicting_mark_break_extent_or_cell_is_not_projected() {
    for doc in [
        table_doc(|_, line, _| line[6] += 1),
        table_doc(|_, line, _| *line.last_mut().unwrap() = 3),
        table_doc(|_, _, page| page[48 + 5] += 1),
        table_doc(|_, _, page| page[48 + 26] += 1),
        table_doc(|_, _, page| page[1] += 1),
        table_doc(|words, _, _| words[55] = 14),
        table_doc(|words, _, _| {
            let i = words
                .windows(5)
                .position(|w| w == [27, 0, 8, 32, 27])
                .unwrap();
            words[i + 3] -= 1;
        }),
        table_doc(|words, _, _| {
            let i = words
                .windows(6)
                .position(|w| w == [28, 48, 12, 0, 36, 68])
                .unwrap();
            words[i + 4] = 33;
        }),
    ] {
        assert!(legacy_pages(&doc, WritingMode::Horizontal).is_none());
    }
}

// One synthetic winding path, with line, 16-bit polygon and cubic records.
fn graphic() -> Vec<u8> {
    let mut d = vec![0; 108];
    let mut count = 1u32;
    let mut record = |kind: u32, values: &[u32]| {
        d.extend(kind.to_le_bytes());
        d.extend((8 + 4 * values.len() as u32).to_le_bytes());
        d.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        count += 1;
    };
    record(70, &[4, 0x2b464d45]);
    record(33, &[]);
    record(98, &[1]);
    let scale = |x: f32| [x.to_bits(), 0, 0, x.to_bits(), 0, 0, 2];
    record(36, &scale(1. / 16.));
    record(39, &[1, 0, 0x332211, 0]);
    record(37, &[1]);
    record(19, &[2]);
    record(59, &[]);
    record(27, &[0, 0]);
    record(54, &[160, 0]);
    record(89, &[0, 0, 0, 0, 1, 160 << 16 | 160]);
    record(88, &[0, 0, 0, 0, 3, 160 << 16, 80 << 16, 0]);
    record(61, &[]);
    record(60, &[]);
    record(62, &[0, 0, 10, 10]);
    record(19, &[1]);
    record(37, &[0x80000000]);
    record(36, &scale(16.));
    let mut identity = [0; 23];
    identity[8] = 0x00aa0029;
    record(76, &identity);
    record(34, &[u32::MAX]);
    record(14, &[0, 16, 20]);
    for (at, n) in [
        (0, 1),
        (4, 108),
        (16, 10),
        (20, 10),
        (32, 1000),
        (36, 1000),
        (40, 0x464d4520),
        (44, 0x10000),
        (48, d.len() as u32),
        (52, count),
        (56, 2),
        (72, 1000),
        (76, 1000),
        (80, 250),
        (84, 250),
        (100, 250000),
        (104, 250000),
    ] {
        d[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }
    let mut bytes = b"JSGrcTxtAlphaImage\0".to_vec();
    bytes.resize(32, 0);
    bytes.extend(d);
    bytes
}

fn poster(graphic: &[u8], version: u16, frame_id: u16) -> Vec<u8> {
    poster_with_figure(graphic, version, frame_id, None)
}

fn poster_with_figure(
    graphic: &[u8],
    version: u16,
    frame_id: u16,
    figure: Option<(&[u8], u32)>,
) -> Vec<u8> {
    let mut dir = vec![0; 176];
    dir[0] = 1;
    dir[16..24].copy_from_slice(&[0, 1, 0, 0, 2, 0, 0, 0]);
    dir[24] = 7;
    for at in [30, 34, 100, 104] {
        dir[at..at + 4].copy_from_slice(&1000u32.to_le_bytes());
    }
    dir[58] = 34;
    dir[62..96].copy_from_slice(&utf16le_bytes("JS.GraphicText.1\0"));
    dir[96..100].copy_from_slice(&u32::from(frame_id).to_le_bytes());
    let n = 1 + u16::from(figure.is_some());
    let mut frames = be(&[1, 4, 2, 1, 257, 4, 0, n]);
    let mut frame = frame_record_fixture(0, n, (2540, 2540, 1000, 1000));
    frame[9] = 1;
    frame[17] = 2;
    frames.extend(frame);
    let mut view = super::native_vertical::view(false, false);
    let mut words = Vec::new();
    for id in 0..n {
        words.extend([
            28, 0, 14, 0, 48, 65535, 1287, 18, id, 0, 14, 0, 0, 31, 28, 1, 7, 0, 0, 1, 29, 2, 30,
            5, 0, 1, 31,
        ]);
    }
    words.push(10);
    let text = body(&words);
    let len = words.len() as u16;
    let line = be(&[
        version,
        0,
        1,
        0,
        3,
        0,
        2,
        0,
        2,
        len,
        0x8003,
        1,
        2,
        (-(len as i16) - 2) as u16,
        3,
    ]);
    let mut page = [0; 90];
    page[1] = 2;
    page[3] = 16;
    page[8] = 1;
    page[13] = 1;
    page[20] = 30;
    page[25] = 370;
    page[27] = 400;
    page[32] = 400;
    page[49] = 1;
    page[50] = 1;
    page[53] = 2;
    page[55] = 2;
    let mut extra = Vec::<(&str, Vec<u8>)>::new();
    if let Some((vector, part)) = figure {
        let mut f = frame_record_fixture(1, 1, (200, 100, 1000, 600));
        f[9] = 4;
        f[17] = 1;
        f[19] = 1;
        frames.extend(f);
        let margin = view
            .windows(6)
            .position(|s| s == [16, 2, 0, 32, 0, 0xd8])
            .unwrap();
        view[margin + 3] = 34;
        view[margin + 5] = 0xf8;
        view.splice(margin + 14..margin + 14, [0, 0]);
        let mut index = be(&[0x030b, 1, 2, 0, 0, 0, 0, 0, 0, 1]);
        push_fdm_index_row(&mut index, 0, 0x0b00, (0, 400, 0, 240));
        let alpha = [40u32, 1, 1, 0, 1, 0, part, 0, 0, 0]
            .into_iter()
            .flat_map(u32::to_be_bytes)
            .collect();
        extra.extend([
            (
                "/Figure",
                be(&[1, 4, 2, 1, 0x0601, 12, 0, 0, 0, 1, 0, 0x100]),
            ),
            ("/FigureData/main_data/FDMVector", vector.to_vec()),
            ("/FigureData/main_data/FDMIndex", index),
            ("/FigureData/main_data/AlphaBlend", alpha),
        ]);
    }
    let page = be(&page);
    let mut streams: Vec<(&str, &[u8])> = vec![
        ("/DocumentText", &text),
        ("/LineMark", &line),
        ("/PageMark", &page),
        (DOCUMENT_VIEW_STYLES_PATH, &view),
        ("/Frame", &frames),
        (EMBEDDING_INFO_PATH, &dir),
        ("/EmbedItems/Embedding 7/EmbeddedPressForPOP", graphic),
        ("/EmbedItems/Embedding 7/\x03EmbeddedPress", b"METAFILE"),
    ];
    streams.extend(extra.iter().map(|(name, data)| (*name, data.as_slice())));
    cfb_with_streams(&streams)
}

#[test]
fn poster_group_needs_matching_offsets_bounds_and_fill_references() {
    let pop = graphic();
    let mut vector = be(&[
        0x100, 0xb60, 134, 1, 0, 65535, 65535, 0, 0, 0, 0, 0, 0, 0, 0, 400, 0, 240,
    ]);
    vector.resize(52, 0);
    extend_units(
        &mut vector,
        &[
            54, 0xff00, 0xa60, 80, 1, 0, 0, 0, 0, 0x800, 0, 0, 0, 0, 0, 0, 400, 0, 240, 0x0033,
            0x2211, 0, 0, 46, 0xff00, 0x460, 34, 0x8000, 8, 0, 0, 0, 0, 200, 0, 120, 196, 116, 0,
            0x5a00, 0,
        ],
    );
    let svg = |d: &[u8], part| {
        let bytes = poster_with_figure(&pop, 0x915, 0, Some((d, part)));
        DocumentCore::from_bytes(&bytes)
            .unwrap()
            .render_page_svg(0)
            .unwrap()
    };
    let good = svg(&vector, 0);
    assert_eq!(good.matches("<path ").count(), 2);
    assert!(
        good.contains(" A ")
            && good.find("FDMVector").unwrap() < good.find("EmbeddedPressForPOP").unwrap()
    );
    assert!(svg(&vector, 1).contains("No extractable text"));
    for offset in [31, 53, 99, 125] {
        let mut broken = vector.clone();
        broken[offset] ^= 16;
        assert!(
            svg(&broken, 0).contains("No extractable text"),
            "offset {offset}"
        );
    }
}

#[test]
fn anchor_only_sheet_paints_one_checked_metafile_without_fabricating_body_text() {
    let pop = graphic();
    for version in [0x915, 0x90b] {
        let bytes = poster(&pop, version, 0);
        let core = DocumentCore::from_bytes(&bytes).unwrap();
        let svg = core.render_page_svg(0).unwrap();
        let layer = core.get_page_layer_tree(0).unwrap();
        assert_eq!(core.page_count(), 1);
        assert_eq!(core.document().plain_text(), "");
        assert_eq!(svg.matches("<path ").count(), 1);
        assert_eq!(layer.matches(r#""type":"path""#).count(), 1);
        for output in [&svg, &layer] {
            assert!(output.contains("M 96.000 96.000L 105.449 96.000"));
            assert!(output.contains("#112233"));
            assert!(!output.contains("No extractable text"));
        }
        assert!(
            DocumentCore::from_bytes_with_limits(&bytes, ParseLimits::DEFAULT.with_max_images(0))
                .is_err()
        );
    }
}

#[test]
fn partial_or_unbound_graphic_keeps_the_diagnostic_and_preserved_bytes() {
    let pop = graphic();
    let mut cases = vec![poster(&pop, 0x915, 1), poster(&pop, 0x908, 0)];
    for offset in [4, 32, 40, 48, 52, 108 + 4, 108 + 12, 108 + 16 + 8 + 12 + 8] {
        let mut broken = pop.clone();
        broken[32 + offset] ^= 1;
        cases.push(poster(&broken, 0x915, 0));
    }
    for offset in [16, 72, 100] {
        let mut broken = pop.clone();
        broken[32 + offset..32 + offset + 4].fill(0);
        cases.push(poster(&broken, 0x915, 0));
    }
    for (i, bytes) in cases.into_iter().enumerate() {
        let core = DocumentCore::from_bytes(&bytes).unwrap();
        let svg = core.render_page_svg(0).unwrap();
        assert!(
            svg.contains("No extractable text"),
            "case {i}, projected={}",
            svg.contains("rjtd-poster")
        );
        assert!(!svg.contains("rjtd-poster"));
        assert_eq!(
            core.document().source_containers().first().unwrap().bytes(),
            bytes
        );
    }
}
