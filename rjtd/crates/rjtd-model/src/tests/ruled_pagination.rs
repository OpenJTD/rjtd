use super::support::{cfb_with_streams, extend_units};
use crate::*;

fn sheet(
    columns: usize,
    edit: impl FnOnce(&mut Vec<u16>, &mut Vec<u16>, &mut Vec<u16>),
) -> Document {
    let multi = columns == 4;
    let mut words = Vec::new();
    let mut lines = vec![if multi { 0x909 } else { 0x908 }, 0, 1, 0, 0, 0, 0, 0, 0];
    let rows = if multi { 8 } else { 2 };
    for row in 0..rows {
        let start = words.len();
        words.extend([
            28, 16, 19, 0, 143, 7, 100, 0, 0, 8, 97, 0, 0, 65535, 0, 19, 0, 16, 31,
        ]);
        for x in [0, 50] {
            words.extend([28, 48, 12, 0, x, x + 48, 255, 0, 12, 0, 48, 31]);
            words.extend([65 + row, if x == 0 { 49 } else { 50 }, 10]);
        }
        words.push(14);
        lines.extend([
            (words.len() - start) as u16,
            if row == 0 && multi {
                11
            } else if row % 2 == 0 {
                3
            } else {
                2
            },
        ]);
    }
    lines.extend([1, if multi { 2 } else { 3 }, 0xff00, 2]);
    lines[4] = rows + 2;
    lines[6] = if multi { 4 } else { rows };
    lines[8] = rows + 1;
    let mut page = vec![0_u16; 48];
    page[3] = 16;
    page[8] = 1;
    page[13] = lines[6] - 1;
    page[20] = 20;
    page[25] = 320;
    page[27] = 340;
    if multi {
        page.extend([0, 0, 3, 1, 0, 4, 0, 8]);
    }
    edit(&mut words, &mut lines, &mut page);
    recorded_doc(columns, &words, &lines, &page)
}

fn recorded_doc(columns: usize, words: &[u16], lines: &[u16], page: &[u16]) -> Document {
    recorded_doc_with_streams(columns, words, lines, page, &[])
}

fn recorded_doc_with_streams(
    columns: usize,
    words: &[u16],
    lines: &[u16],
    page: &[u16],
    extra: &[(&str, &[u8])],
) -> Document {
    let multi = columns > 1;
    let mut view = vec![0; 10];
    let mut record = |code: u16, payload: &[u8]| {
        extend_units(&mut view, &[code, payload.len() as u16]);
        view.extend(payload);
    };
    let mut size = vec![0; 266 + usize::from(multi)];
    let width = if multi { 35200_u32 } else { 10000 };
    size[2..6].copy_from_slice(&(width << 8).to_be_bytes());
    size[6..10].copy_from_slice(&(14000_u32 << 8).to_be_bytes());
    record(0x1001, &size);
    let mut margins = vec![];
    extend_units(&mut margins, &[0xf8, 1000, 1000, 1000, 1000, 400]);
    margins.resize(34 + usize::from(multi), 0);
    if columns == 2 {
        margins[1] = 0x78;
        margins.truncate(33);
        margins[14..16].copy_from_slice(&700u16.to_be_bytes());
    }
    record(0x1002, &margins);
    let mut font = vec![0; 20];
    font[0] = 0x1f;
    font[3..5].copy_from_slice(&320_u16.to_be_bytes());
    record(0x1006, &font);
    record(0x100b, &[2, 0, 13, 0, 4, 0, 0, 0, 8]);

    let mut text = vec![0; 32];
    text[..8].copy_from_slice(b"SsmgV.01");
    text[20..28].copy_from_slice(b"TextV.01");
    text[28..32].copy_from_slice(&(words.len() as u32).to_be_bytes());
    extend_units(&mut text, words);
    let bytes = |w: &[u16]| w.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<_>>();
    let line = bytes(lines);
    let mark = bytes(page);
    let mut paper = bytes(&[0, 3, 0, 12, 0, 2, 0, 0, if multi { 2 } else { 1 }, 16]);
    if columns == 2 {
        extend_units(&mut paper, &[0, 2, 2, 16, 0, 4, 2, 0]);
    }
    let mut streams = vec![
        ("/DocumentText", text.as_slice()),
        ("/LineMark", &line),
        ("/PageMark", &mark),
        ("/PaperMark", &paper),
        (DOCUMENT_VIEW_STYLES_PATH, &view),
    ];
    streams.extend_from_slice(extra);
    parse_document(&cfb_with_streams(&streams)).unwrap()
}

#[test]
fn renders_native_cells_between_the_surrounding_paragraphs_once() {
    let mut words = "BEFORE\n".encode_utf16().collect::<Vec<_>>();
    let mut lines = vec![0x908, 0, 1, 0, 9, 0, 7, 0, 8, words.len() as u16, 3];
    for row in *b"AB" {
        words.push(14);
        lines.extend([1, 2]);
        let start = words.len();
        words.extend([
            28, 16, 19, 0, 143, 7, 100, 0, 0, 8, 97, 0, 0, 65535, 0, 19, 0, 16, 31,
        ]);
        for (x, column) in [(4, b'1'), (54, b'2')] {
            words.extend([28, 48, 12, 0, x, x + 44, 255, 0, 12, 0, 48, 31]);
            words.extend([u16::from(row), u16::from(column)]);
        }
        words.push(14);
        lines.extend([(words.len() - start) as u16, 3]);
    }
    words.push(14);
    words.extend("AFTER\n".encode_utf16());
    lines.extend([1, 2, 6, 3, 1, 3, 0xff00, 2]);
    let mut page = [0_u16; 48];
    page[3] = 16;
    page[8] = 1;
    page[13] = 6;
    page[20] = 222;
    page[25] = 370;
    page[27] = 592;
    let mut text = vec![0; 32];
    text[..8].copy_from_slice(b"SsmgV.01");
    text[20..28].copy_from_slice(b"TextV.01");
    text[28..32].copy_from_slice(&(words.len() as u32).to_be_bytes());
    extend_units(&mut text, &words);
    text.push(0);
    text.extend((words.len() as u32).to_be_bytes());
    text.push(0xff);
    let mut line_mark = Vec::new();
    let mut page_mark = Vec::new();
    extend_units(&mut line_mark, &lines);
    extend_units(&mut page_mark, &page);
    let mut document = parse_document(&cfb_with_streams(&[
        ("/DocumentText", &text),
        ("/LineMark", &line_mark),
        ("/PageMark", &page_mark),
        (
            DOCUMENT_VIEW_STYLES_PATH,
            &super::native_vertical::view(false, false),
        ),
    ]))
    .unwrap();
    document.push_font(DocumentFont::new("/Font", 1, 0, "MS Gothic", Vec::new()));
    document.push_font(DocumentFont::new("/Font", 2, 0, "Latin Face", Vec::new()));
    let core = DocumentCore::from_document(document);
    let svg = core.render_page_svg(0).unwrap();
    assert_eq!(svg.matches("rjtd-native-control-table-cell").count(), 4);
    for cell in svg.split("rjtd-native-control-table-cell").skip(1) {
        let (attributes, _) = cell.split_once('>').unwrap();
        assert!(attributes.contains("font-family=\"&apos;Latin Face&apos;, &apos;MS Gothic&apos;"));
    }
    let layer = core.get_page_layer_tree(0).unwrap();
    assert!(layer.contains("'Latin Face', 'MS Gothic'"));
    let mut tail = svg.as_str();
    for label in ["BEFORE", "A1", "A2", "B1", "B2", "AFTER"] {
        let token = format!(">{label}</text>");
        assert_eq!(svg.matches(&token).count(), 1);
        tail = tail.split_once(&token).expect("text in source order").1;
    }
}

#[test]
fn ruled_cells_share_rows_and_keep_source_positions() {
    for columns in [1, 4] {
        let doc = sheet(columns, |_, _, _| {});
        let core = DocumentCore::from_document(doc.clone());
        assert_eq!(core.page_count(), 1);
        assert_eq!(core.page_layout().landscape(), columns == 4);
        let lines = core.page_text_lines(0).unwrap();
        assert_eq!(lines.len(), 4 * columns);
        assert!(lines.iter().all(|l| l.recorded_slot.is_some()));
        let a = core.cursor_rect_for(0, 0).unwrap();
        let b = core.cursor_rect_for(1, 0).unwrap();
        let c = core.cursor_rect_for(2, 0).unwrap();
        assert_eq!(a.y, b.y);
        assert!(a.x < b.x && c.y > a.y);
        assert!(
            core.hit_test(0, b.x + 0.1, b.y + 1.0)
                .unwrap()
                .contains(r#""paragraphIndex":1,"#)
        );
        let svg = core.render_page_svg(0).unwrap();
        assert_eq!(svg.matches(">A1</text>").count(), 1);
        let layer = core.get_page_layer_tree(0).unwrap();
        assert_eq!(
            layer.matches("legacy-ruled-sheet-candidate").count(),
            lines.len()
        );
        assert!(matches!(
            DocumentCore::from_document_with_limits(
                doc,
                ParseLimits::DEFAULT.with_max_page_lines(lines.len() - 1)
            ),
            Err(Error::ResourceLimit {
                resource: "document page lines",
                ..
            })
        ));
    }
}

#[test]
fn projected_sheet_is_not_a_layout_edit_when_saving() {
    let doc = sheet(4, |_, _, _| {});
    let source = doc.source_containers()[0].bytes().to_vec();
    let mut core = DocumentCore::from_document(doc);
    assert!(core.recorded_layout.is_some());
    assert_eq!(core.save_jtd(source.len()).unwrap(), source);
    assert!(core.save_jtd(source.len() - 1).is_err());
    let projection = core.page_layout;
    core.page_layout = projection.with_margin_px(11.0);
    assert!(core.save_jtd(source.len()).is_err());
    core.page_layout = projection;
    core.set_writing_mode(WritingMode::VerticalRl);
    assert!(core.save_jtd(source.len()).is_err());
    core.set_writing_mode(WritingMode::Horizontal);
    assert_eq!(core.save_jtd(source.len()).unwrap(), source);
}

#[test]
fn ruled_sheets_require_consistent_ranges_cells_and_paper() {
    for doc in [
        sheet(1, |words, _, _| words[5] = 8),
        sheet(1, |words, _, _| words[23] = 55),
        sheet(1, |words, _, _| words[6] = 200),
        sheet(1, |words, _, _| words[49] = 12),
        sheet(1, |_, lines, _| lines[9] -= 1),
        sheet(1, |_, _, page| page[13] = 0),
        sheet(1, |_, _, page| page[27] = 0),
        sheet(4, |_, lines, _| lines[14] = 2),
        sheet(4, |_, _, page| page[49] = 1),
        sheet(4, |_, _, page| *page.last_mut().unwrap() += 3),
    ] {
        assert!(legacy_pages(&doc, WritingMode::Horizontal).is_none());
    }
    assert!(legacy_pages(&sheet(1, |_, _, _| {}), WritingMode::VerticalRl).is_none());
}

#[test]
fn logical_break_requires_paired_ranges_on_one_sheet() {
    for (page_index, control, flag, accepted) in [
        (0, 12, 0x82, true),
        (1, 12, 0x82, false),
        (0, 11, 0x82, false),
        (0, 12, 2, false),
    ] {
        let doc = sheet(4, |words, lines, page| {
            // End the section, break, then reopen it on the same paper.
            let at: usize = lines[9..17].iter().step_by(2).map(|v| *v as usize).sum();
            words.splice(
                at..at,
                [
                    28, 32, 12, 0, 1, 0, 0, 0, 12, 0, 32, 31, 10, control, 28, 32, 12, 0, 0, 1, 0,
                    0, 12, 0, 32, 31, 10,
                ],
            );
            lines.splice(17..17, [13, 11, 1, flag, 13, 11]);
            lines[24] = 2;
            lines[4] += 3;
            lines[6] += 2;
            lines[8] += 3;
            page[13] += 2;
            page[49] = page_index;
            page[51] = 0;
            page[53] += 2;
            page[55] += 3;
        });
        assert_eq!(
            legacy_pages(&doc, WritingMode::Horizontal).is_some(),
            accepted
        );
        let core = DocumentCore::from_document(doc);
        assert_eq!(
            core.sheet_panels(),
            accepted.then_some(("horizontal-ruled", 2))
        );
        assert_eq!(
            core.get_document_info()
                .contains(r#""renderedSheets":1,"panelsPerSheet":2,"panelCount":2"#),
            accepted
        );
    }
}

fn page_headers(ranges: &[(u16, u16, u16, u16)]) -> Vec<u16> {
    let mut v = vec![0u16; 6];
    v[3] = 16;
    for &(page, flags, start, end) in ranges {
        v.extend([0, page, flags, 0, 0, start, 0, end]);
        v.extend([0; 34]);
    }
    v[20] = 20;
    v[25] = 320;
    v[27] = 340;
    v
}

#[test]
fn empty_source_page_and_paired_panel_have_distinct_ownership() {
    let page = page_headers(&[(0, 1, 0, 1), (1, 1, 2, 2)]);
    let mut lines = [0x908, 0, 1, 0, 4, 0, 2, 0, 1, 2, 3, 1, 2, 0xfffc, 3, 0, 2];
    let doc = recorded_doc(1, &[65, 10, 10, 10, 10], &lines, &page);
    let core = DocumentCore::from_document(doc.clone());
    assert_eq!(core.page_count(), 2);
    assert_eq!(core.sheet_panels(), None);
    assert_eq!(core.page_text_lines(0).unwrap()[0].text(), "A");
    assert!(core.page_text_lines(1).unwrap().is_empty());
    assert!(matches!(
        DocumentCore::from_document_with_limits(doc, ParseLimits::DEFAULT.with_max_pages(1)),
        Err(Error::ResourceLimit { .. })
    ));
    // Neither a page tail containing text nor an inconsistent reset may
    // be silently discarded as whitespace.
    assert!(
        legacy_pages(
            &recorded_doc(1, &[65, 10, 10, 66, 10], &lines, &page),
            WritingMode::Horizontal
        )
        .is_none()
    );
    lines[13] = 0xfffd;
    assert!(
        legacy_pages(
            &recorded_doc(1, &[65, 10, 10, 10], &lines, &page),
            WritingMode::Horizontal
        )
        .is_none()
    );

    let page = page_headers(&[(0, 1, 0, 1), (0, 3, 2, 3)]);
    let lines = [
        0x909, 0, 1, 0, 5, 0, 2, 0, 4, 2, 3, 1, 0x82, 2, 3, 1, 2, 0xfff9, 2,
    ];
    let doc = recorded_doc(2, &[65, 10, 12, 66, 10], &lines, &page);
    let core = DocumentCore::from_document(doc);
    assert_eq!(core.page_count(), 1);
    assert!(core.page_layout().landscape());
    assert_eq!(
        core.document()
            .metadata()
            .saved_logical_page_count_candidate(),
        None
    );
    assert_eq!(core.sheet_panels(), Some(("horizontal-flow", 2)));
    assert!(core.get_document_info().contains(r#""sheetLayoutCandidate":{"basis":"horizontal-flow","renderedSheets":1,"panelsPerSheet":2,"panelCount":2,"decoded":false}"#));
    let a = core.cursor_rect_for(0, 0).unwrap();
    let b = core.cursor_rect_for(1, 0).unwrap();
    assert!(a.x < b.x && a.y == b.y);
    let doc = recorded_doc(
        2,
        &[65, 10, 12, 66, 10],
        &lines,
        &page_headers(&[(0, 1, 0, 1), (1, 3, 2, 3)]),
    );
    assert!(legacy_pages(&doc, WritingMode::Horizontal).is_none());
    assert_eq!(DocumentCore::from_document(doc).sheet_panels(), None);
}

#[test]
fn flow_panels_require_consistent_markers_without_changing_rendering() {
    let make = |checkpoint| {
        let lines = [
            0x909, 0, 1, 0, 5, 0, checkpoint, 0, 4, 2, 3, 1, 0x82, 2, 3, 1, 2, 0xfff9, 2,
        ];
        let page = page_headers(&[(0, 1, 0, 1), (0, 3, 2, 3)]);
        DocumentCore::from_document(recorded_doc(2, &[65, 10, 12, 66, 10], &lines, &page))
    };
    let valid = make(2);
    assert_eq!(valid.sheet_panels(), Some(("horizontal-flow", 2)));
    assert_eq!(make(1).sheet_panels(), None);
    // A conflicting PaperMark blocks the extra metadata, but it must
    // not alter a row plan whose own LineMark and PageMark agree.
    let mut conflict = valid.document().clone();
    let mut entries = conflict.paper_marks()[0].entries().to_vec();
    entries.swap(1, 2);
    conflict.paper_marks[0] = DocumentPaperMark::new("/PaperMark", 3, 12, 2, entries);
    let conflict = DocumentCore::from_document(conflict);
    assert!(conflict.recorded_layout.is_some());
    assert_eq!(conflict.sheet_panels(), None);
    assert_eq!(
        valid.render_page_svg(0).unwrap(),
        conflict.render_page_svg(0).unwrap()
    );
    assert_eq!(
        valid.get_page_layer_tree(0).unwrap(),
        conflict.get_page_layer_tree(0).unwrap()
    );
    let mut no_paper = valid.document().clone();
    no_paper.paper_marks.clear();
    assert_eq!(DocumentCore::from_document(no_paper).sheet_panels(), None);
}

#[test]
fn continuation_requires_body_extent_and_independent_page_mark() {
    let mut pages = page_headers(&[(0, 1, 0, 1), (1, 1, 2, 2), (2, 1, 4, 5)]);
    let mut lines = [
        0x908, 0, 1, 0, 4, 0, 2, 0, 1, 2, 3, 2, 2, 0xfffb, 3, 10, 2, 2, 3, 1, 2, 0xfff3, 3,
    ];
    let text = "A\nB\n\nC\nD\nE\n".encode_utf16().collect::<Vec<_>>();
    let doc = recorded_doc(1, &text, &lines, &pages);
    let core = DocumentCore::from_document(doc.clone());
    assert_eq!(core.page_count(), 3);
    let body = (0..3)
        .map(|i| {
            core.page_text_lines(i)
                .unwrap()
                .iter()
                .map(PageTextLine::text)
                .collect::<String>()
        })
        .collect::<Vec<_>>();
    assert_eq!(body, ["AB", "CD", "E"]);
    let mut edited = doc;
    edited.blocks[0] = Block::Paragraph(Paragraph::from_text("changed"));
    assert!(legacy_pages(&edited, WritingMode::Horizontal).is_none());
    for end in [17, 20, 21, 22] {
        assert!(
            legacy_pages(
                &recorded_doc(1, &text, &lines[..end], &pages),
                WritingMode::Horizontal
            )
            .is_none()
        );
    }
    lines[21] += 1;
    assert!(
        legacy_pages(
            &recorded_doc(1, &text, &lines, &pages),
            WritingMode::Horizontal
        )
        .is_none()
    );
    lines[21] -= 1;
    pages[95] = 3;
    assert!(
        legacy_pages(
            &recorded_doc(1, &text, &lines, &pages),
            WritingMode::Horizontal
        )
        .is_none()
    );
}

#[cfg(feature = "bitmap-images")]
#[test]
fn recorded_picture_only_follows_a_unique_bounded_owner() {
    use super::fdm_and_embedded_press::{
        frame_record_fixture, image_payload_with_header_fixture, minimal_png_payload,
    };
    let mut info = vec![0; 16];
    info[0] = 1;
    let name = "JS.PictureCtrl.1\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    let mut entry = [0; 46];
    entry[..8].copy_from_slice(&[0, 1, 0, 0, 2, 0, 0, 0]);
    entry[8] = 1;
    entry[14] = 60;
    entry[18] = 90;
    entry[42] = name.len() as u8;
    info.extend(entry);
    info.extend(name);
    let mut trailer = [0; 80];
    trailer[4] = 60;
    trailer[8] = 90;
    info.extend(trailer);
    let mut frames = vec![0; FRAME_RECORD_HEADER_BYTES];
    frames[FRAME_RECORD_DECLARED_COUNT_OFFSET + 1] = 1;
    let mut frame = frame_record_fixture(0, 1, (0, 0, 60, 90));
    frame[9] = 1;
    frame[17] = 1;
    frame[23] = 1;
    frames.extend(frame);
    let png = minimal_png_payload();
    let (mut contents, _, _) = image_payload_with_header_fixture(png.len());
    contents[4..8].copy_from_slice(&60u32.to_le_bytes());
    contents[8..12].copy_from_slice(&90u32.to_le_bytes());
    contents.extend(png);
    let build = |contents: &[u8], duplicate: bool| {
        let anchor = [28, 0, 14, 0, 48, 65535, 0x507, 18, 0, 0, 14, 0, 0, 31];
        let mut words = vec![65, 10];
        words.extend(anchor);
        if duplicate {
            words.extend(anchor);
        }
        words.extend([66, 10]);
        let lines = [
            0x908,
            0,
            1,
            0,
            4,
            0,
            1,
            0,
            3,
            2,
            3,
            words.len() as u16 - 2,
            0x8003,
            1,
            2,
            0xfff0,
            2,
        ];
        DocumentCore::from_document(recorded_doc_with_streams(
            1,
            &words,
            &lines,
            &page_headers(&[(0, 1, 0, 0), (1, 1, 1, 2)]),
            &[
                ("/Frame", &frames),
                (EMBEDDING_INFO_PATH, &info),
                ("/EmbedItems/Embedding 1/Contents", contents),
            ],
        ))
    };
    let label = "rjtd-recorded-picture";
    let core = build(&contents, false);
    assert_eq!(core.page_count(), 2);
    assert!(!core.render_page_svg(0).unwrap().contains(label));
    assert!(image_payload_diagnostics(&core).is_empty());
    let svg = core.render_page_svg(1).unwrap();
    assert_eq!(svg.matches(label).count(), 1);
    assert!(svg.contains(&format!(
        "x=\"{:.3}\"",
        hundredth_millimeters_to_css_px(4970)
    )));
    assert!(
        core.get_page_layer_tree(1)
            .unwrap()
            .contains("DocumentText+Frame+EmbeddingInfo+Contents")
    );
    let other = build(&contents, true);
    assert!(!other.render_page_svg(1).unwrap().contains(label));
    contents[4] = 61;
    let unbound = build(&contents, false);
    assert!(!unbound.render_page_svg(1).unwrap().contains(label));
    assert_eq!(image_payload_diagnostics(&unbound).len(), 1);
    contents[4] = 60;
    assert!(
        !build(&contents[..contents.len() - 1], false)
            .render_page_svg(1)
            .unwrap()
            .contains(label)
    );
}
