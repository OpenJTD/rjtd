use super::*;

#[test]
#[cfg(feature = "rendering")]
fn blank_paragraphs_require_bounding_literal_text() {
    let parse = |source: &str| {
        let mut builder = DocumentTextModelBuilder::default();
        builder.push_text_run(source, None);
        Document::new(Metadata::default(), builder.finish().0)
    };
    for source in ["\nA\n\nB\n", "A\r\n\r\nB\r\n\r\n", "A\r\rB"] {
        let doc = parse(source);
        assert_eq!(doc.plain_text(), "A\n\nB\n");
        let core = DocumentCore::from_document(doc);
        let lines = core.page_text_lines(0).unwrap();
        assert_eq!(
            lines.iter().map(PageTextLine::text).collect::<Vec<_>>(),
            ["A", "", "B"]
        );
    }
    assert_eq!(parse("A\n\n\nB").plain_text(), "A\n\n\nB\n");
    assert!(parse("\n\n").blocks().is_empty());
    let mut builder = DocumentTextModelBuilder::default();
    builder.push_text_run("A\n", None);
    builder.push_text_run("\nB", None);
    assert_eq!(builder.finish().0.len(), 2);
}

fn paragraph_break_fixture(left: &str, header: &[u16], right: &str) -> Document {
    let mut units = left.encode_utf16().collect::<Vec<_>>();
    units.extend(header);
    units.extend(right.encode_utf16());
    let mut bytes = vec![0; 32];
    bytes[..8].copy_from_slice(b"SsmgV.01");
    bytes[20..28].copy_from_slice(b"TextV.01");
    bytes[28..32].copy_from_slice(&(units.len() as u32).to_be_bytes());
    for unit in units {
        bytes.extend(unit.to_be_bytes());
    }
    parse_document(&cfb_with_streams(&[("/DocumentText", &bytes)])).unwrap()
}

#[test]
fn paragraph_spacing_preserves_bounded_breaks_on_either_side() {
    let spacing = [
        28, 16, 18, 0, 0x22, 2, 0x8000, 100, 0x23, 2, 0x8000, 0, 65535, 0, 18, 0, 16, 31,
    ];
    let bare = [28, 16, 10, 0, 65535, 0, 10, 0, 16, 31];
    let mut repeated = bare.to_vec();
    repeated.push(10);
    repeated.extend(bare);
    assert_eq!(
        paragraph_break_fixture("A\n", &repeated, "\nB").plain_text(),
        "A\n\n\nB\n"
    );
    let mut table = spacing.to_vec();
    table.push(14);
    assert_eq!(
        paragraph_break_fixture("A\n", &table, "\nB").plain_text(),
        "A\nB\n"
    );
    for (left, right, expected) in [
        ("A\n", "B", "A\nB\n"),
        ("A\n", "\nB", "A\n\nB\n"),
        ("A\n\n", "\nB", "A\n\n\nB\n"),
        ("A\r\n\r\n", "B", "A\n\nB\n"),
        ("A", "\nB", "A\nB\n"),
        ("A\n", "\n", "A\n"),
    ] {
        let doc = paragraph_break_fixture(left, &spacing, right);
        assert_eq!(doc.plain_text(), expected);
        assert_eq!(doc.text_control_boundaries().len(), 1);
        if right.ends_with('B') {
            let Block::Paragraph(last) = doc.blocks().last().unwrap() else {
                panic!()
            };
            let Inline::Text(run) = &last.inlines()[0] else {
                panic!()
            };
            assert_eq!(
                run.source_span().unwrap().unit_start(),
                16 + left.len() + spacing.len() + right.len() - 1
            );
        }
    }
}

#[test]
fn structural_and_unverified_headers_do_not_create_blank_paragraphs() {
    for header in [
        [28, 16, 14, 0, 0x8f, 2, 0, 0, 65535, 0, 14, 0, 16, 31],
        [28, 16, 14, 0, 0x22, 3, 0x8000, 100, 65535, 0, 14, 0, 16, 31],
        [
            28, 16, 14, 0, 0x22, 2, 0x8000, 5001, 65535, 0, 14, 0, 16, 31,
        ],
        [28, 0, 14, 0, 0x30, 65535, 0x507, 0x12, 0, 0, 14, 0, 0, 31],
    ] {
        assert_eq!(
            paragraph_break_fixture("A\n", &header, "\nB").plain_text(),
            "A\nB\n"
        );
    }
}

#[test]
#[cfg(feature = "rendering")]
fn fallback_counts_only_real_paragraph_rows_in_preflight_and_output() {
    let layout = PageLayout::default();
    let mode = WritingMode::Horizontal;
    let doc = Document::from_plain_text("A\nB\n\nC\n\n\nD");
    let pages = paginate_document_text(&doc, layout, mode);
    assert_eq!(
        pages[0].iter().map(PageTextLine::text).collect::<Vec<_>>(),
        ["A", "B", "", "C", "", "", "D"]
    );
    let doc = Document::from_plain_text(&"A\n".repeat(136));
    let shape = page_output_shape(&doc, layout, mode).unwrap();
    let pages = paginate_document_text(&doc, layout, mode);
    assert_eq!(shape.lines, 136);
    assert_eq!(shape.pages, 136usize.div_ceil(layout.lines_per_page(mode)));
    assert_eq!(pages.len(), shape.pages);
    assert_eq!(pages.iter().flatten().count(), shape.lines);
}

#[test]
fn modern_page_size_records_keep_stock_dimensions_and_explicit_orientation_distinct() {
    let make = |landscape: bool, mismatch: bool| {
        let extra = if landscape { 9 } else { 0 };
        let mut payload = vec![0; 258 + extra];
        if landscape {
            payload[0] = 14;
            payload[1..5].copy_from_slice(&29700_u32.to_be_bytes());
            payload[5..9].copy_from_slice(&21000_u32.to_be_bytes());
        }
        payload[extra..extra + 6].copy_from_slice(&[u8::from(landscape), 4, 1, 0, 0, 0]);
        for (offset, value) in [
            (126, 21000_u32),
            (130, 29700),
            (154, if mismatch { 14800 } else { 21000 }),
            (158, 29700),
        ] {
            payload[offset + extra..offset + extra + 4].copy_from_slice(&value.to_le_bytes());
        }
        let mut bytes = vec![0; 32];
        for (code, value) in [
            (0x1001_u16, payload.as_slice()),
            (0x1007, &[1]),
            (0x1008, &[2]),
            (0x1009, &[3]),
        ] {
            bytes.extend(code.to_be_bytes());
            bytes.extend((value.len() as u16).to_be_bytes());
            bytes.extend(value);
        }
        bytes
    };
    let portrait = page_size_mm100_from_document_view_styles(&make(false, false)).unwrap();
    let landscape = page_size_mm100_from_document_view_styles(&make(true, false)).unwrap();
    assert_eq!(portrait.0, landscape.1);
    assert_eq!(portrait.1, landscape.0);
    assert!(landscape.0 > landscape.1);
    let shifted = |mismatch| {
        let mut bytes = make(false, mismatch);
        bytes[34..36].copy_from_slice(&259u16.to_be_bytes());
        bytes.splice(36..38, [0x40, 8, 4]);
        bytes
    };
    assert_eq!(
        modern_document_view_size_mm100(&shifted(false)),
        Some(portrait)
    );
    assert!(modern_document_view_size_mm100(&shifted(true)).is_none());
    let mut unknown = shifted(false);
    unknown[36] = 0x41;
    assert!(modern_document_view_size_mm100(&unknown).is_none());
    assert!(page_size_mm100_from_document_view_styles(&make(false, true)).is_none());
}

#[test]
fn section_setting_records_reject_unknown_ids_and_do_not_hide_visible_text() {
    let make = |id: u16| {
        let words = [0x1c, 0x20, 12, 0, 0x10, id, 0, 1, 12, 0, 0x20, 0x1f, 10, 65];
        let mut bytes = vec![0; 32];
        bytes[..8].copy_from_slice(b"SsmgV.01");
        bytes[20..28].copy_from_slice(b"TextV.01");
        bytes[28..32].copy_from_slice(&(words.len() as u32).to_be_bytes());
        for word in words {
            bytes.extend(word.to_be_bytes());
        }
        DocumentTextFlow::from_map("/DocumentText", &bytes, &map_document_text(&bytes))
    };
    let flow = make(1);
    assert_eq!(native_section_marker(&flow.events()[0]), Some(1));
    assert!(native_section_setting_line(&flow, 16, 29));
    assert!(!native_section_setting_line(&flow, 16, 30));
    assert_eq!(native_section_marker(&make(2).events()[0]), None);
}

#[test]
fn toc_settings_do_not_consume_ink_rows_or_create_entries_from_unknown_contexts() {
    let make = |kind: u16, tag: u16, setup: &str| {
        let mut words = vec![0x1c, 0x20, 12, 0, kind, 0, 0, 0, 12, 0, 0x20, 0x1f];
        words.extend(setup.encode_utf16());
        words.extend("TITLE".encode_utf16());
        words.extend([
            0x1c, 0, 17, 0, 9, 375, 31, 0x90, 0, 2, tag, 0, 0, 17, 0, 0, 0x1f,
        ]);
        words.extend([0x1c, 1, 7, 0, 0, 1, 0x1d, 5, 0x1e, 5, 0, 1, 0x1f]);
        words.extend("7\n".encode_utf16());
        words.extend([0x1c, 0x20, 12, 0, 0x31, 0, 0, 0, 12, 0, 0x20, 0x1f, 10]);
        words.extend("BODY".encode_utf16());
        let mut bytes = vec![0; 32];
        bytes[..8].copy_from_slice(b"SsmgV.01");
        bytes[20..28].copy_from_slice(b"TextV.01");
        bytes[28..32].copy_from_slice(&(words.len() as u32).to_be_bytes());
        for word in words {
            bytes.extend(word.to_be_bytes());
        }
        parse_document(&cfb_with_streams(&[("/DocumentText", &bytes)])).unwrap()
    };
    let doc = make(0x30, 0xf81e, "\n");
    assert_eq!(doc.toc_entries().len(), 1);
    assert_eq!(
        (
            doc.toc_entries()[0].title(),
            doc.toc_entries()[0].page_label()
        ),
        ("TITLE", "7")
    );
    let flow = doc.document_text_flow().unwrap();
    let scope = native_toc_source_scope(&doc);
    assert!(native_toc_setting_line(flow, scope, 16, 29));
    assert!(!native_toc_setting_line(flow, scope, 16, 34));
    let spaced = make(0x30, 0xf81e, " \n");
    assert!(!native_toc_setting_line(
        spaced.document_text_flow().unwrap(),
        native_toc_source_scope(&spaced),
        16,
        30
    ));
    assert!(make(0x32, 0xf81e, "\n").toc_entries().is_empty());
    assert!(make(0x30, 0xf81f, "\n").toc_entries().is_empty());
}

#[test]
fn inline_source_spans_cover_visible_utf16_units_while_flow_preserves_wrappers() {
    let mut units = vec![0x1c, 1, 7, 0, 0, 1, 0x1d];
    units.extend("A😀Z".encode_utf16());
    units.extend([0x1e, 5, 0, 1, 0x1f]);
    let mut bytes = vec![0; 32];
    bytes[..8].copy_from_slice(b"SsmgV.01");
    bytes[20..28].copy_from_slice(b"TextV.01");
    bytes[28..32].copy_from_slice(&(units.len() as u32).to_be_bytes());
    for unit in units {
        bytes.extend(unit.to_be_bytes());
    }
    let document = parse_document(&cfb_with_streams(&[("/DocumentText", &bytes)])).unwrap();
    let Block::Paragraph(paragraph) = &document.blocks()[0] else {
        panic!("paragraph");
    };
    let Inline::Text(run) = &paragraph.inlines()[0] else {
        panic!("text");
    };
    let span = run.source_span().unwrap();
    assert_eq!((span.unit_start(), span.unit_end()), (23, 27));
    assert_eq!(
        bytes[span.byte_start()..span.byte_end()],
        "A😀Z"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect::<Vec<_>>()
    );
    let event = document
        .document_text_flow()
        .unwrap()
        .events()
        .iter()
        .find(|event| event.kind() == DocumentTextFlowKind::Inline)
        .unwrap();
    assert_eq!((event.unit_start(), event.unit_end()), (22, 28));
    assert_eq!(document.raw_streams()[0].bytes(), bytes);
}
use crate::*;
#[cfg(feature = "rendering")]
use rjtd_core::font_stream::FONT_STREAM_PATH;

#[test]
#[cfg(feature = "rendering")]
fn document_core_decodes_page_size_from_document_view_styles() {
    let view_styles = document_view_styles_page_size_fixture(14_800, 21_000);
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (DOCUMENT_VIEW_STYLES_PATH, &view_styles),
    ]);
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();

    assert!((core.page_width_px() - 559.4).abs() < 0.2);
    assert!((core.page_height_px() - 793.7).abs() < 0.2);
    assert!(
        core.get_page_def(0)
            .unwrap()
            .contains("\"landscape\":false")
    );

    core.set_file_name("a5.jtd");
    assert_eq!(core.writing_mode(), WritingMode::Horizontal);
    assert!((core.page_width_px() - 559.4).abs() < 0.2);
    assert!((core.page_height_px() - 793.7).abs() < 0.2);
    assert!(
        core.get_page_def(0)
            .unwrap()
            .contains("\"landscape\":false")
    );
}

#[test]
#[cfg(feature = "rendering")]
fn document_core_prefers_page_layout_style_over_document_view_styles_page_size() {
    let view_styles = document_view_styles_page_size_fixture(16_395, 29_700);
    let page_layout_style = page_layout_style_page_size_fixture(21_000, 29_700);
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (DOCUMENT_VIEW_STYLES_PATH, &view_styles),
        (PAGE_LAYOUT_STYLE_PATH, &page_layout_style),
    ]);

    let core = DocumentCore::from_bytes(&bytes).unwrap();

    assert!((core.page_width_px() - 793.7).abs() < 0.2);
    assert!((core.page_height_px() - 1122.5).abs() < 0.2);
    assert!(
        core.get_page_def(0)
            .unwrap()
            .contains("\"landscape\":false")
    );
}

#[test]
#[cfg(feature = "rendering")]
fn document_core_uses_page_layout_margins_before_view_defaults() {
    let page = page_layout_style_margins_fixture([2469, 2469, 3175, 3175]);
    let view = view_style_margins_fixture([2000, 3000, 3000, 3000]);
    let core = DocumentCore::from_bytes(&cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture_for("P01")),
        (PAGE_LAYOUT_STYLE_PATH, &page),
        (DOCUMENT_VIEW_STYLES_PATH, &view),
    ]))
    .unwrap();
    let layout = core.page_layout();
    assert!((layout.margin_left_px() - 120.0).abs() < 0.001);
    assert!((layout.margin_top_px() - 93.316_536).abs() < 0.001);
    assert!((layout.body_width_px() - 576.0).abs() < 0.01);
    assert!(core.get_page_def(0).unwrap().contains("\"marginTop\":93.3"));
    assert!(
        core.get_page_info(0)
            .unwrap()
            .contains("\"marginLeft\":120.0")
    );
    assert!(core.render_page_svg(0).unwrap().contains("x=\"120.0\""));
}

#[test]
#[cfg(feature = "rendering")]
fn document_core_keeps_asymmetric_view_margins_and_rejects_invalid_bounds() {
    let view = view_style_margins_fixture([5000, 3000, 3000, 3000]);
    let core = DocumentCore::from_bytes(&cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture_for("P01")),
        (DOCUMENT_VIEW_STYLES_PATH, &view),
    ]))
    .unwrap();
    assert!(core.page_layout().margin_top_px() > core.page_layout().margin_left_px());
    assert!(
        core.get_page_info(0)
            .unwrap()
            .contains("\"marginTop\":189.0")
    );

    let page = page_layout_style_margins_fixture([2469, 2469, 20000, 20000]);
    let invalid = DocumentCore::from_bytes(&cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture_for("P01")),
        (PAGE_LAYOUT_STYLE_PATH, &page),
        (DOCUMENT_VIEW_STYLES_PATH, &view),
    ]))
    .unwrap();
    assert_eq!(invalid.page_layout().margin_left_px(), APP_PAGE_MARGIN_PX);
}

#[cfg(feature = "rendering")]
pub(super) fn view_style_margins_fixture(margins: [u16; 4]) -> Vec<u8> {
    let mut bytes = vec![0; 10];
    bytes.extend_from_slice(&[0x10, 2, 0, 32, 0, 0xd8]);
    extend_units(&mut bytes, &margins);
    bytes.extend_from_slice(&[0; 22]);
    for code in [0x1006_u16, 0x1007, 0x1008] {
        bytes.extend_from_slice(&code.to_be_bytes());
        bytes.extend_from_slice(&[0, 1, 0]);
    }
    bytes
}

#[cfg(feature = "rendering")]
pub(super) fn page_layout_style_margins_fixture(margins: [u16; 4]) -> Vec<u8> {
    let mut bytes = page_layout_style_page_size_fixture(21590, 27940);
    let offset = bytes
        .windows(5)
        .position(|w| w == [0x40, 2, 0, 1, 0])
        .unwrap();
    let mut record = vec![0x40, 2, 0, 39, 0xfe, 0x80, 0];
    extend_units(&mut record, &margins);
    record.resize(43, 0);
    bytes.splice(offset..offset + 5, record);
    let len = read_be16_at(&bytes, 0x116).unwrap() + 38;
    bytes[0x116..0x118].copy_from_slice(&len.to_be_bytes());
    bytes
}

#[test]
#[cfg(feature = "rendering")]
fn preserves_all_frame_record_bytes_beyond_the_diagnostic_prefix() {
    let mut row = frame_record_fixture(0, 1, (0, 568, 6350, 1704));
    row[58..60].copy_from_slice(&[0x12, 0x34]);
    let mut frame = vec![0; 16];
    frame[14..16].copy_from_slice(&1_u16.to_be_bytes());
    frame.extend_from_slice(&row);
    let document = parse_document(&cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        ("/Frame", &frame),
    ]))
    .unwrap();
    assert_eq!(document.object_frame_records()[0].raw_bytes(), row);
    assert_eq!(document.object_frame_records()[0].row_prefix(), &row[..16]);
}

#[cfg(feature = "rendering")]
pub(super) fn document_view_styles_sequential_fixture(first_code: u16) -> Vec<u8> {
    // Build a minimal sequential style stream with 4 records.
    // The sequential record parser requires >= 4 records to accept a sequence.
    // Each record: code u16be, length u16be, payload bytes.
    let mut bytes = vec![0u8; 10]; // 10-byte header prefix
    for i in 0..4u16 {
        let code = first_code + i;
        bytes.extend_from_slice(&code.to_be_bytes()); // code
        bytes.extend_from_slice(&0x0001_u16.to_be_bytes()); // length = 1
        bytes.push(0x00); // payload
    }
    bytes
}

#[test]
#[cfg(feature = "rendering")]
fn document_core_keeps_document_view_styles_writing_mode_candidate_diagnostic_only() {
    // 0x1001 is observed in both vertical and horizontal reference-PDF
    // samples, so it must remain a candidate rather than render authority.
    let vertical_styles = document_view_styles_sequential_fixture(0x1001);
    let bytes_v = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (DOCUMENT_VIEW_STYLES_PATH, &vertical_styles),
    ]);
    let core_v = DocumentCore::from_bytes(&bytes_v).unwrap();
    assert_eq!(core_v.writing_mode(), WritingMode::Horizontal);
    let info_v = core_v.get_document_info();
    assert!(info_v.contains("\"writingMode\":\"horizontal\""));
    assert!(info_v.contains(
        "\"writingModeDecision\":{\"selected\":\"horizontal\",\"source\":\"default-horizontal\""
    ));
    assert!(info_v.contains("\"computedBeforeRuntimeOverride\":\"horizontal\""));
    assert!(info_v.contains("\"documentViewStylesCandidate\":\"vertical-rl\""));
    assert!(info_v.contains("\"sourceDocumentLayoutHintCandidate\":null"));
    assert!(info_v.contains("\"paperMarkCandidate\":null"));
    assert!(info_v.contains("\"documentViewStylesDisagreesWithSelected\":true"));
    assert!(info_v.contains("\"writingModeCandidateFromDocumentViewStyles\":\"vertical-rl\""));
    assert!(info_v.contains("\"writingModeCandidateFromDocumentViewStylesSourceBacked\":true"));
    assert!(info_v.contains("\"writingModeCandidateFromDocumentViewStylesFirstRecordCode\":4097"));
    assert!(
        info_v.contains(
            "\"writingModeCandidateFromDocumentViewStylesFirstRecordCodeHex\":\"0x1001\""
        )
    );

    // DocumentViewStyles whose first sequential record is 0x1002 (not 0x1001) → horizontal
    let horizontal_styles = document_view_styles_sequential_fixture(0x1002);
    let bytes_h = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (DOCUMENT_VIEW_STYLES_PATH, &horizontal_styles),
    ]);
    let core_h = DocumentCore::from_bytes(&bytes_h).unwrap();
    assert_eq!(core_h.writing_mode(), WritingMode::Horizontal);
    let info_h = core_h.get_document_info();
    assert!(info_h.contains("\"writingMode\":\"horizontal\""));
    assert!(info_h.contains(
        "\"writingModeDecision\":{\"selected\":\"horizontal\",\"source\":\"default-horizontal\""
    ));
    assert!(info_h.contains("\"computedBeforeRuntimeOverride\":\"horizontal\""));
    assert!(info_h.contains("\"documentViewStylesCandidate\":\"horizontal\""));
    assert!(info_h.contains("\"sourceDocumentLayoutHintCandidate\":null"));
    assert!(info_h.contains("\"paperMarkCandidate\":null"));
    assert!(info_h.contains("\"documentViewStylesDisagreesWithSelected\":false"));
    assert!(info_h.contains("\"writingModeCandidateFromDocumentViewStyles\":\"horizontal\""));
    assert!(info_h.contains("\"writingModeCandidateFromDocumentViewStylesSourceBacked\":true"));
    assert!(info_h.contains("\"writingModeCandidateFromDocumentViewStylesFirstRecordCode\":4098"));
    assert!(
        info_h.contains(
            "\"writingModeCandidateFromDocumentViewStylesFirstRecordCodeHex\":\"0x1002\""
        )
    );
}

#[test]
#[cfg(feature = "rendering")]
fn parser_preserves_auto_text_info_candidates() {
    let auto_text = auto_text_info_fixture("銀河鉄道の夜");
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (rjtd_core::auto_text_info::AUTO_TEXT_INFO_PATH, &auto_text),
    ]);

    let document = parse_document(&bytes).unwrap();

    assert_eq!(document.auto_texts().len(), 1);
    assert_eq!(document.auto_texts()[0].source_stream(), "/AutoTextInfo");
    assert_eq!(document.auto_texts()[0].text(), "銀河鉄道の夜");

    let mut core = DocumentCore::from_document(document);
    core.set_file_name("a5.jtd");
    let info = core.get_document_info();
    assert!(info.contains("\"autoTextCount\":1"));
    assert!(info.contains("\"text\":\"銀河鉄道の夜\""));
}

#[test]
#[cfg(feature = "rendering")]
fn document_core_renders_ruby_annotations_in_svg_and_layer_tree() {
    let bytes = cfb_with_document_text(document_text_with_ruby());
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();
    core.set_writing_mode(WritingMode::VerticalRl);

    let svg = core.render_page_svg(0).unwrap();
    assert!(svg.contains("class=\"rjtd-ruby\""));
    assert!(svg.contains("ごご"));

    let layer_tree = core.get_page_layer_tree(0).unwrap();
    assert!(layer_tree.contains("\"rubyText\":\"ごご\""));
    assert!(layer_tree.contains("\"type\":\"ruby\""));
}

#[test]
#[cfg(feature = "rendering")]
fn document_text_control_table_accepts_configured_empty_gap_boundary() {
    let payload = document_text_with_table_row_gap(DOCUMENT_TEXT_CONTROL_TABLE_MAX_EMPTY_GAP_ROWS);
    let map = map_document_text(&payload);
    let flow = DocumentTextFlow::from_map("/DocumentText", &payload, &map);
    let candidates = table_candidates_from_document_text_controls(&flow, 0);

    assert_eq!(candidates.len(), 1);
    let candidate = &candidates[0];
    assert_eq!(candidate.kind(), "documentTextControlRunTableCandidate");
    assert_eq!(candidate.interval_count(), 6);
    assert_eq!(candidate.cell_count_candidate(), 18);
    assert_eq!(candidate.non_empty_cell_count_candidate(), 18);

    let grid = candidate.column_segment_grid_candidate().unwrap();
    assert_eq!(grid.row_count(), 6);
    assert_eq!(grid.column_count(), 3);
    assert_eq!(grid.cell_count(), 18);
}

#[test]
#[cfg(feature = "rendering")]
fn document_text_control_table_splits_gap_larger_than_boundary() {
    let payload =
        document_text_with_table_row_gap(DOCUMENT_TEXT_CONTROL_TABLE_MAX_EMPTY_GAP_ROWS + 1);
    let map = map_document_text(&payload);
    let flow = DocumentTextFlow::from_map("/DocumentText", &payload, &map);
    let candidates = table_candidates_from_document_text_controls(&flow, 0);

    assert_eq!(candidates.len(), 2);
    for candidate in &candidates {
        assert_eq!(candidate.kind(), "documentTextControlRunTableCandidate");
        assert_eq!(candidate.interval_count(), 3);
        assert_eq!(candidate.cell_count_candidate(), 9);
        assert_eq!(candidate.non_empty_cell_count_candidate(), 9);

        let grid = candidate.column_segment_grid_candidate().unwrap();
        assert_eq!(grid.row_count(), 3);
        assert_eq!(grid.column_count(), 3);
        assert_eq!(grid.cell_count(), 9);
    }
}

#[test]
#[cfg(feature = "rendering")]
fn sparse_document_text_controls_preserve_empty_cells_as_table_evidence() {
    let payload = document_text_with_sparse_table_rows();
    let map = map_document_text(&payload);
    let flow = DocumentTextFlow::from_map("/DocumentText", &payload, &map);
    let candidates = sparse_table_candidates_from_document_text_controls(&flow, 7);

    assert_eq!(candidates.len(), 1);
    let candidate = &candidates[0];
    assert_eq!(candidate.index(), 7);
    assert_eq!(
        candidate.kind(),
        "sparseDocumentTextControlRunTableCandidate"
    );
    assert!(candidate.is_sparse_document_text_control_run_candidate());
    assert_eq!(
        candidate.rule(),
        "sparse-document-text-001c-cells-with-000e-row-breaks"
    );
    assert_eq!(candidate.interval_count(), 4);
    assert!(!candidate.is_row_like());
    assert_eq!(candidate.max_column_segment_count(), 4);
    assert_eq!(candidate.cell_count_candidate(), 14);
    assert_eq!(candidate.non_empty_cell_count_candidate(), 4);
    assert_eq!(candidate.empty_cell_count_candidate(), 10);
    assert_eq!(candidate.intervals()[0].text_preview(), "\t\t(1)表面積\t");
    assert_eq!(candidate.intervals()[2].text_preview(), "\tＡＢ ＝ ｃｍ\t");
    let topology = candidate.sparse_topology_candidate().unwrap();
    assert_eq!(topology.row_count(), 4);
    assert_eq!(topology.max_column_count(), 4);
    assert_eq!(topology.cell_count(), 14);
    assert_eq!(topology.empty_cell_count(), 10);
    assert_eq!(topology.non_empty_cell_count(), 4);
    assert_eq!(topology.rows()[0].first_non_empty_column_index(), Some(2));
    assert_eq!(topology.rows()[0].last_non_empty_column_index(), Some(2));
    assert_eq!(topology.rows()[2].first_non_empty_column_index(), Some(1));
    assert_eq!(topology.columns()[0].non_empty_cell_count(), 0);
    assert_eq!(topology.columns()[1].non_empty_cell_count(), 3);
    assert_eq!(topology.columns()[2].non_empty_cell_count(), 1);
    assert_eq!(topology.columns()[3].empty_cell_count(), 2);

    let json = table_candidates_json(&candidates);
    assert!(json.contains("\"sparse\":true"));
    assert!(json.contains("\"sparseObservedTable\":{\"source\":\"sparseDocumentTextControlRows\""));
    assert!(json.contains("\"topologyCandidate\":{\"source\":\"sparseDocumentTextControlRows\""));
    assert!(
        json.contains("\"sparseTopologyCandidate\":{\"source\":\"sparseDocumentTextControlRows\"")
    );
    assert!(json.contains("\"firstNonEmptyColumnIndex\":2"));
    assert!(json.contains("\"observedCellCount\":4"));
    assert!(json.contains("\"firstNonEmptyRowIndex\":1"));
    assert!(json.contains("\"emptyCellCountCandidate\":10"));
    assert!(json.contains("\"rows\":["));
    assert!(json.contains("\"columns\":["));
    assert!(json.contains("\"cells\":["));
    assert!(json.contains("\"empty\":true"));
    assert!(json.contains("\"columnSegments\":[{\"index\":0,\"kind\":\"label\""));
    assert!(json.contains("\"sourceStart\":"));
    assert!(json.contains("\"sourceEnd\":"));
}

#[test]
#[cfg(feature = "rendering")]
fn document_core_edits_body_paragraphs_and_rebuilds_pages() {
    let document = Document::from_plain_text("銀河鉄道\n午后");
    let mut core = DocumentCore::from_document(document);

    assert_eq!(core.get_section_count(), 1);
    assert_eq!(core.get_paragraph_count(0).unwrap(), 2);
    assert_eq!(core.get_paragraph_length(0, 0).unwrap(), 4);
    assert_eq!(core.get_text_range(0, 0, 1, 2).unwrap(), "河鉄");

    let inserted = core.insert_text(0, 0, 4, "の夜").unwrap();
    assert_eq!(inserted, "{\"ok\":true,\"charOffset\":6}");
    assert_eq!(core.get_text_range(0, 0, 0, 10).unwrap(), "銀河鉄道の夜");
    assert!(core.render_page_svg(0).unwrap().contains("銀河鉄道の夜"));
    assert_eq!(
        core.get_caret_position(),
        "{\"sectionIndex\":0,\"paragraphIndex\":0,\"charOffset\":6}"
    );

    let split = core.split_paragraph(0, 0, 2).unwrap();
    assert_eq!(split, "{\"ok\":true,\"paraIdx\":1,\"charOffset\":0}");
    assert_eq!(core.get_paragraph_count(0).unwrap(), 3);
    assert_eq!(core.get_text_range(0, 0, 0, 10).unwrap(), "銀河");
    assert_eq!(core.get_text_range(0, 1, 0, 10).unwrap(), "鉄道の夜");

    let deleted = core.delete_text(0, 1, 0, 2).unwrap();
    assert_eq!(deleted, "{\"ok\":true,\"charOffset\":0}");
    assert_eq!(core.get_text_range(0, 1, 0, 10).unwrap(), "の夜");

    let merged = core.merge_paragraph(0, 1).unwrap();
    assert_eq!(merged, "{\"ok\":true,\"paraIdx\":0,\"charOffset\":2}");
    assert_eq!(core.get_paragraph_count(0).unwrap(), 2);
    assert_eq!(core.get_text_range(0, 0, 0, 10).unwrap(), "銀河の夜");
}

#[test]
fn builds_document_from_structured_document_text_elements() {
    let parsed = rjtd_core::document_text::parse_document_text(&document_text_with_inline());
    let document = Document::from_document_text(&parsed);

    assert_eq!(document.blocks().len(), 2);
    assert_eq!(document.text_control_boundaries().len(), 1);
    assert_eq!(document.text_control_boundaries()[0].index(), 0);
    assert_eq!(document.text_control_boundaries()[0].code(), 0x001c);
    assert!(
        document.text_control_boundaries()[0]
            .source_span()
            .is_none()
    );
    match &document.blocks()[0] {
        Block::Paragraph(paragraph) => {
            assert_eq!(paragraph.inlines().len(), 3);
            assert_text_inline(&paragraph.inlines()[0], "一、");
            assert_text_inline(&paragraph.inlines()[1], "午后");
            assert_text_inline(&paragraph.inlines()[2], "の授業");
        }
        Block::Unknown(_) => panic!("expected paragraph"),
    }
    match &document.blocks()[1] {
        Block::Paragraph(paragraph) => assert_text_inline(&paragraph.inlines()[0], "二、"),
        Block::Unknown(_) => panic!("expected paragraph"),
    }
}

#[test]
fn preserves_skipped_inline_text_as_unknown_object() {
    let parsed =
        rjtd_core::document_text::parse_document_text(&document_text_with_skipped_inline());
    let document = Document::from_document_text(&parsed);

    assert_eq!(document.blocks().len(), 1);
    assert_eq!(document.unknown_objects().len(), 1);
    assert_eq!(
        document.unknown_objects()[0].source().tag(),
        Some(DOCUMENT_TEXT_INLINE_START_TAG)
    );
    assert!(!document.unknown_objects()[0].payload().is_empty());
    match &document.blocks()[0] {
        Block::Paragraph(paragraph) => assert_text_inline(&paragraph.inlines()[0], "本文"),
        Block::Unknown(_) => panic!("expected paragraph"),
    }
}

#[test]
fn promotes_ruby_base_and_annotation_to_structured_inline() {
    let parsed = rjtd_core::document_text::parse_document_text(&document_text_with_ruby());
    let document = Document::from_document_text(&parsed);

    assert!(document.unknown_objects().is_empty());
    assert_eq!(document.blocks().len(), 1);
    match &document.blocks()[0] {
        Block::Paragraph(paragraph) => {
            assert_eq!(paragraph.inlines().len(), 3);
            assert_text_inline(&paragraph.inlines()[0], "一、");
            assert_ruby_inline(&paragraph.inlines()[1], "午后", "ごご");
            assert_text_inline(&paragraph.inlines()[2], "の授業");
        }
        Block::Unknown(_) => panic!("expected paragraph"),
    }
}

#[test]
fn ruby_pairs_keep_the_observed_selector_and_the_original_reading() {
    for (base, reading) in [(1u16, 0x80u16), (3, 0x82), (9, 0x88), (0x11, 0x90)] {
        for selector in [reading, reading + 0x800] {
            let raw = ruby_with_selectors(base, selector);
            let parsed = rjtd_core::document_text::parse_document_text(&raw);
            let document = Document::from_document_text(&parsed);
            assert_eq!(document.plain_text(), "一、午后の授業\n");
            let Block::Paragraph(para) = &document.blocks()[0] else {
                unreachable!()
            };
            assert_ruby_inline(&para.inlines()[1], "午后", "ごご");
            let Inline::Ruby(ruby) = &para.inlines()[1] else {
                unreachable!()
            };
            assert_eq!(ruby.annotation_selector(), selector);
            assert_eq!(ruby.annotation_source().payload(), &raw[34..54]);
        }
    }
}

#[test]
fn mismatched_and_incomplete_annotations_stay_opaque() {
    let mut broken = document_text_with_ruby();
    broken[55] = 0;
    for raw in [ruby_with_selectors(3, 0x0088), broken] {
        let parsed = rjtd_core::document_text::parse_document_text(&raw);
        let document = Document::from_document_text(&parsed);
        assert_eq!(document.plain_text(), "一、午后の授業\n");
        assert_eq!(document.unknown_objects().len(), 1);
        let Block::Paragraph(para) = &document.blocks()[0] else {
            unreachable!()
        };
        assert_text_inline(&para.inlines()[1], "午后");
    }
}

#[test]
#[cfg(feature = "rendering")]
fn parser_keeps_ruby_base_source_spans_when_promoting_text_runs() {
    let raw = document_text_with_ruby();
    let document = parse_document(&cfb_with_document_text(raw.clone())).unwrap();
    let Block::Paragraph(paragraph) = &document.blocks()[0] else {
        unreachable!()
    };
    let Inline::Ruby(ruby) = &paragraph.inlines()[1] else {
        unreachable!()
    };
    let span = ruby.base_source_span().unwrap();
    assert_eq!(
        &raw[span.byte_start()..span.byte_end()],
        "午后"
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect::<Vec<_>>()
            .as_slice()
    );
    let unit = span.unit_start();
    let core = DocumentCore::from_document(document);
    assert!(core.page_text_advance_targets(0).unwrap().contains(&unit));
}

#[test]
#[cfg(feature = "rendering")]
fn grouped_source_ruby_uses_backend_base_width_and_rejects_unknown_grouping() {
    let make = |group: u16| {
        let mut body = document_text_with_ruby();
        let record = [0x1c_u16, 0, 12, 0, 5, 0, 517, group, 12, 0, 0, 0x1f];
        body.splice(6..6, record.into_iter().flat_map(u16::to_be_bytes));
        let mut bytes = vec![0; 32];
        bytes[..8].copy_from_slice(b"SsmgV.01");
        bytes[20..28].copy_from_slice(b"TextV.01");
        bytes[28..32].copy_from_slice(&((body.len() / 2) as u32).to_be_bytes());
        let count = (body.len() / 2) as u32;
        bytes.extend(body);
        bytes.push(0);
        bytes.extend(count.to_be_bytes());
        bytes.push(0xff);
        parse_document(&cfb_with_streams(&[
            ("/DocumentText", &bytes),
            (
                DOCUMENT_VIEW_STYLES_PATH,
                &super::native_vertical::view(false, false),
            ),
        ]))
        .unwrap()
    };
    let core = DocumentCore::from_document(make(512));
    let Block::Paragraph(paragraph) = &core.document().blocks()[0] else {
        unreachable!()
    };
    let Inline::Ruby(ruby) = &paragraph.inlines()[1] else {
        unreachable!()
    };
    let unit = ruby.base_source_span().unwrap().unit_start();
    assert!(source_group_ruby_candidate(
        core.document(),
        ruby.base_source_span().unwrap(),
        ruby.annotation_text()
    ));
    let svg = core
        .render_page_svg_with_text_widths(0, &BTreeMap::from([(unit, 40.0)]))
        .unwrap();
    assert!(svg.contains("data-group-ruby-candidate=\"true\""));
    assert!(svg.contains("letter-spacing=\"13.008\""));
    let unknown = DocumentCore::from_document(make(513));
    let svg = unknown.render_page_svg(0).unwrap();
    assert!(!svg.contains("data-group-ruby-candidate"));
    assert!(svg.contains(">ごご</text>"));
}

#[test]
#[cfg(feature = "rendering")]
fn parser_builds_model_and_preserves_raw_document_text_stream() {
    let bytes = cfb_with_document_text(document_text_fixture());
    let document = parse_document(&bytes).unwrap();

    assert_eq!(document.blocks().len(), 1);
    match &document.blocks()[0] {
        Block::Paragraph(paragraph) => match &paragraph.inlines()[0] {
            Inline::Text(run) => {
                let span = run.source_span().unwrap();
                assert_eq!(span.byte_start(), 10);
                assert_eq!(span.byte_end(), 14);
                assert_eq!(span.unit_start(), 5);
                assert_eq!(span.unit_end(), 7);
            }
            Inline::Ruby(_) => panic!("expected text inline"),
            Inline::Unknown(_) => panic!("expected text inline"),
        },
        Block::Unknown(_) => panic!("expected paragraph"),
    }
    assert_eq!(document.raw_streams().len(), 1);
    assert_eq!(document.raw_streams()[0].name(), "/DocumentText");
    assert_eq!(document.raw_streams()[0].bytes(), &document_text_fixture());

    let layer_tree = DocumentCore::from_document(document)
        .get_page_layer_tree(0)
        .unwrap();
    assert!(layer_tree.contains("\"stableSourceKey\":\"section:0/para:0/char:0\""));
    assert!(layer_tree.contains("\"jtdByteRange\":{\"start\":10,\"end\":14}"));
    assert!(layer_tree.contains("\"jtdUnitRange\":{\"start\":5,\"end\":7}"));
}

#[test]
#[cfg(feature = "rendering")]
fn parser_preserves_initial_named_segment_text_in_model_and_render_sources() {
    let mut text = b"SsmgV.01".to_vec();
    for word in [0_u16, 1, 0, 0x0100, 0, 3] {
        text.extend_from_slice(&word.to_be_bytes());
    }
    text.extend_from_slice(b"TextV.01");
    text.extend_from_slice(&8_u32.to_be_bytes());
    for word in "PAGE 01\n".encode_utf16() {
        text.extend_from_slice(&word.to_be_bytes());
    }
    // A style-tail marker must not become body text or a render source.
    text.extend_from_slice(&[0, 0x1f, 0, b'X']);
    let document = parse_document(&cfb_with_document_text(text.clone())).unwrap();
    assert_eq!(document.raw_streams()[0].bytes(), text);

    let core = DocumentCore::from_document(document);
    assert_eq!(core.plain_text(), "PAGE 01\n");
    let svg = core.render_page_svg(0).unwrap();
    assert!(svg.contains(">PAGE 01</text>"));
    let layers = core.get_page_layer_tree(0).unwrap();
    assert!(layers.contains("\"jtdByteRange\":{\"start\":32,\"end\":46}"));
    assert!(layers.contains("\"jtdUnitRange\":{\"start\":16,\"end\":23}"));
}

#[test]
fn text_range_overlap_uses_utf16_units_for_supplementary_characters() {
    let mut bytes = vec![0, 0x001f];
    for unit in "A𠮷B".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    let map = map_document_text(&bytes);
    let entry = &map.entries()[0];

    assert_eq!(range_text_overlap(entry, 2, 4), "𠮷");
    assert_eq!(range_text_overlap(entry, 4, 5), "B");
    assert_eq!(range_text_overlap(entry, 1, 5), "A𠮷B");
    assert_eq!(range_text_overlap(entry, 5, 6), "");
}

#[test]
#[cfg(feature = "rendering")]
fn renders_explicit_text_style_sizes_in_svg_and_layer_tree() {
    let mut bytes = b"SsmgV.01".to_vec();
    for word in [0_u16, 1, 0, 0x0100, 0, 2] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes.extend_from_slice(b"TextV.01");
    bytes.extend_from_slice(&11_u32.to_be_bytes());
    for word in "small\nlarge".encode_utf16() {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes.extend_from_slice(&[
        0xfe, 2, 2, 0x01, 0x72, 0xff, 0, 0, 0, 0, 0, 5, 0xfe, 2, 2, 0x01, 0xee, 0xff, 0, 0, 0, 0,
        0, 4,
    ]);
    let core = DocumentCore::from_bytes(&cfb_with_document_text(bytes)).unwrap();

    let svg = core.render_page_svg(0).unwrap();
    assert!(svg.contains("font-size=\"14.0\""), "{svg}");
    assert!(svg.contains("font-size=\"18.7\""), "{svg}");
    let layers = core.get_page_layer_tree(0).unwrap();
    assert!(layers.contains("\"fontSize\":13.984"));
    assert!(layers.contains("\"fontSize\":18.671"));
    assert!(layers.contains("\"fontSizeBasis\":\"document-text-style-property-2\""));
}

#[test]
#[cfg(feature = "rendering")]
fn renders_document_default_font_size_and_restores_it_after_explicit_reset() {
    let mut text = b"SsmgV.01".to_vec();
    for word in [0_u16, 1, 0, 0x0100, 0, 2] {
        text.extend_from_slice(&word.to_be_bytes());
    }
    text.extend_from_slice(b"TextV.01");
    text.extend_from_slice(&17_u32.to_be_bytes());
    for word in "plain\nlarge\nplain".encode_utf16() {
        text.extend_from_slice(&word.to_be_bytes());
    }
    text.extend_from_slice(&[
        0, 0, 0, 0, 6, 0xfe, 2, 2, 0x01, 0xee, 0xff, 0, 0, 0, 0, 0, 4, 0xfe, 2, 2, 0, 0, 0xff, 0,
        0, 0, 0, 0, 5,
    ]);
    let mut view = vec![0; 10];
    view.extend_from_slice(&[0x10, 0x06, 0, 20, 0x1f, 0, 0, 0x01, 0x72]);
    view.extend_from_slice(&[0; 15]);
    for code in [0x1007_u16, 0x1008, 0x1009] {
        view.extend_from_slice(&code.to_be_bytes());
        view.extend_from_slice(&[0, 1, 0]);
    }
    let core = DocumentCore::from_bytes(&cfb_with_streams(&[
        ("/DocumentText", &text),
        (DOCUMENT_VIEW_STYLES_PATH, &view),
    ]))
    .unwrap();
    let svg = core.render_page_svg(0).unwrap();
    assert_eq!(svg.matches("font-size=\"14.0\"").count(), 2, "{svg}");
    assert_eq!(svg.matches("font-size=\"18.7\"").count(), 1, "{svg}");
    let layers = core.get_page_layer_tree(0).unwrap();
    assert_eq!(
        layers
            .matches("\"fontSizeBasis\":\"document-view-style-1006-default\"")
            .count(),
        2
    );
    assert_eq!(
        layers
            .matches("\"fontSizeBasis\":\"document-text-style-property-2\"")
            .count(),
        1
    );

    for (offset, value) in [(14, 0x1e), (17, 0xff)] {
        let mut unsupported = view.clone();
        unsupported[offset] = value;
        if offset == 17 {
            unsupported[18] = 0xfe;
        }
        let document = parse_document(&cfb_with_streams(&[
            ("/DocumentText", &text),
            (DOCUMENT_VIEW_STYLES_PATH, &unsupported),
        ]))
        .unwrap();
        assert_eq!(document_default_font_size_px(&document), None);
    }
}

#[test]
fn parser_preserves_layout_box_streams_for_box_text_projection() {
    let layout_box = layout_box_record_fixture(50, 120, 320);
    let layout_box_text = layout_box_text_plain_block_fixture("本文テキスト");
    let layout_box_text_positions = layout_box_text_position_tables_fixture();
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (LAYOUT_BOX_PATH, &layout_box),
        (LAYOUT_BOX_TEXT_PATH, &layout_box_text),
        (
            LAYOUT_BOX_TEXT_POSITION_TABLES_PATH,
            &layout_box_text_positions,
        ),
    ]);

    let document = parse_document(&bytes).unwrap();

    assert!(
        document
            .raw_streams()
            .iter()
            .any(|stream| stream.name() == LAYOUT_BOX_PATH && stream.bytes() == layout_box)
    );
    assert!(
        document.raw_streams().iter().any(
            |stream| stream.name() == LAYOUT_BOX_TEXT_PATH && stream.bytes() == layout_box_text
        )
    );
    assert!(document.raw_streams().iter().any(|stream| stream.name()
        == LAYOUT_BOX_TEXT_POSITION_TABLES_PATH
        && stream.bytes() == layout_box_text_positions));
}

#[test]
#[cfg(feature = "rendering")]
fn layout_box_control_only_records_do_not_become_visible_title_text() {
    let words = [
        0x001c_u16, 0, 14, 0, 0x0030, 0xffff, 0x0507, 0x0012, 6, 0, 14, 0, 0, 0x001f, 0x001c, 1, 7,
        0, 0, 1, 0x001d, 2, 0x001e, 5, 0, 1, 0x001f,
    ];
    let mut bytes = b"TextV.01".to_vec();
    bytes.extend_from_slice(&(words.len() as u32).to_be_bytes());
    extend_units(&mut bytes, &words);
    let blocks = layout_box_text_blocks(&bytes);
    assert_eq!(blocks.len(), 1);
    assert!(blocks[0].fragments.is_empty());
}

#[test]
#[cfg(feature = "rendering")]
fn layout_box_text_preserves_initial_text_and_utf16_source_ranges() {
    let mut content = "𠮷野\n".encode_utf16().collect::<Vec<_>>();
    content.extend_from_slice(&[0x001c, 0x0010, 10, 0, 0xffff, 0, 10, 0, 0x0010, 0x001f]);
    content.extend("body".encode_utf16());
    let mut bytes = b"TextV.01".to_vec();
    bytes.extend_from_slice(&(content.len() as u32).to_be_bytes());
    extend_units(&mut bytes, &content);
    let blocks = layout_box_text_blocks(&bytes);
    assert_eq!(blocks[0].fragments.len(), 2);
    assert_eq!(blocks[0].fragments[0].text, "𠮷野");
    assert_eq!(blocks[0].fragments[0].source_span.byte_start(), 12);
    assert_eq!(blocks[0].fragments[0].source_span.unit_start(), 6);
    assert_eq!(blocks[0].fragments[1].text, "body");
}

#[test]
#[cfg(feature = "rendering")]
fn layout_box_text_projection_decodes_plain_textv_blocks() {
    let mut document = Document::from_plain_text("既存本文");
    document.push_raw_stream(RawStream::new(
        LAYOUT_BOX_PATH,
        layout_box_record_fixture(50, 120, 320),
    ));
    document.push_raw_stream(RawStream::new(
        LAYOUT_BOX_TEXT_PATH,
        layout_box_text_plain_block_fixture(
            "世の中には忘れられない顔がある。逆にすぐ忘れる顔もある。",
        ),
    ));
    document.push_raw_stream(RawStream::new(
        LAYOUT_BOX_TEXT_POSITION_TABLES_PATH,
        layout_box_text_position_tables_fixture(),
    ));
    let core = DocumentCore::from_document(document);

    let layer_tree = core.get_page_layer_tree(0).unwrap();
    let svg = core.render_page_svg(0).unwrap();

    assert!(layer_tree.contains("\"sourceStream\":\"/LayoutBoxText\""));
    assert!(layer_tree.contains("\"projectionKind\":\"layoutBoxTextProjection\""));
    assert!(layer_tree.contains("\"layoutFields\""));
    assert!(layer_tree.contains("世の中には忘れられない顔"));
    assert!(svg.contains("rjtd-layout-box-text-projection"));
    assert!(svg.contains("世の中には忘れられない顔"));
}

#[test]
#[cfg(feature = "rendering")]
fn parser_preserves_font_stream_entries_as_document_fonts() {
    let font_stream = font_stream_fixture(&[(1, "Times New Roman", 18), (2, "ＭＳ 明朝", 18)]);
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (FONT_STREAM_PATH, &font_stream),
    ]);

    let document = parse_document(&bytes).unwrap();

    assert_eq!(document.fonts().len(), 2);
    assert_eq!(document.fonts()[0].source_stream(), FONT_STREAM_PATH);
    assert_eq!(document.fonts()[0].id(), 1);
    assert_eq!(document.fonts()[0].name(), "Times New Roman");
    assert_eq!(document.fonts()[1].name(), "ＭＳ 明朝");
    assert!(!document.fonts()[0].raw().is_empty());

    let core = DocumentCore::from_document(document);
    let info = core.get_document_info();
    assert!(info.contains("\"fallbackFont\":\"ＭＳ 明朝\""));
    assert!(info.contains("\"fontsUsed\":[\"Times New Roman\",\"ＭＳ 明朝\"]"));
    assert!(info.contains("\"fontCount\":2"));
    assert!(info.contains("\"sourceStream\":\"/Font\""));

    let svg = core.render_page_svg(0).unwrap();
    assert!(svg.contains("font-family=\"&apos;ＭＳ 明朝&apos;, &apos;MS Mincho&apos;"));
    assert!(svg.contains("&apos;Hiragino Mincho ProN&apos;"));
    assert!(!svg.contains("&amp;apos;"));
    let layer_tree = core.get_page_layer_tree(0).unwrap();
    assert!(layer_tree.contains("\"fontFamily\":\"'ＭＳ 明朝', 'MS Mincho'"));
}

#[test]
#[cfg(feature = "rendering")]
fn parser_preserves_document_text_control_boundaries_with_source_spans() {
    let bytes = cfb_with_document_text(document_text_with_inline());
    let document = parse_document(&bytes).unwrap();

    assert_eq!(document.text_control_boundaries().len(), 1);
    let boundary = &document.text_control_boundaries()[0];
    assert_eq!(boundary.index(), 0);
    assert_eq!(boundary.code(), 0x001c);
    let span = boundary.source_span().unwrap();
    assert_eq!(span.byte_start(), 6);
    assert_eq!(span.byte_end(), 8);
    assert_eq!(span.unit_start(), 3);
    assert_eq!(span.unit_end(), 4);

    let info = DocumentCore::from_document(document).get_document_info();
    assert!(info.contains("\"textControlBoundaryCount\":1"));
    assert!(info.contains("\"codeHex\":\"0x001c\""));
    assert!(
        info.contains(
            "\"sourceSpan\":{\"byteStart\":6,\"byteEnd\":8,\"unitStart\":3,\"unitEnd\":4}"
        )
    );
    assert!(info.contains("\"decoded\":false"));
}

#[test]
#[cfg(feature = "rendering")]
fn parser_preserves_text_count_ranges_as_observed_model_data() {
    let position_table = text_count_table_fixture();
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (
            rjtd_core::document_text_position::DOCUMENT_TEXT_POSITION_TABLES_PATH,
            &position_table,
        ),
    ]);
    let document = parse_document(&bytes).unwrap();

    assert_eq!(document.text_count_ranges().len(), 2);
    let first = &document.text_count_ranges()[0];
    assert_eq!(first.index(), 0);
    assert_eq!(first.family(), "be0");
    assert_eq!(first.start(), 0x1234);
    assert_eq!(first.end(), 0x1250);
    assert_eq!(first.span(), 0x1c);
    assert_eq!(first.declared_start(), 0x1234);
    assert_eq!(first.declared_end(), 0x1250);
    assert_eq!(first.tail_fields()[..2], [0x0101, 0x0005]);
    assert!(first.document_text_overlaps().is_empty());
    assert_eq!(first.raw().len(), 29);

    let core = DocumentCore::from_document(document);
    let info = core.get_document_info();
    assert!(info.contains("\"textCountRangeCount\":2"));
    assert!(info.contains("\"family\":\"be0\""));
    assert!(info.contains("\"tailFields\":[257,5"));
    assert!(info.contains("\"documentTextOverlaps\":[]"));
    assert!(info.contains("\"controlRangeOverlaps\":[]"));
    assert!(info.contains("\"decoded\":false"));
}

#[test]
#[cfg(feature = "rendering")]
fn parser_maps_text_count_ranges_to_source_text_overlaps() {
    let position_table = text_count_table_fixture_with_ranges(&[(10, 14), (5, 7)]);
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (
            rjtd_core::document_text_position::DOCUMENT_TEXT_POSITION_TABLES_PATH,
            &position_table,
        ),
    ]);
    let document = parse_document(&bytes).unwrap();

    let byte_overlaps = document.text_count_ranges()[0].document_text_overlaps();
    assert_eq!(byte_overlaps.len(), 1);
    assert_eq!(byte_overlaps[0].basis(), TextCountRangeOverlapBasis::Byte);
    assert_eq!(byte_overlaps[0].block_index(), 0);
    assert_eq!(byte_overlaps[0].inline_index(), 0);
    assert_eq!(byte_overlaps[0].source_start(), 10);
    assert_eq!(byte_overlaps[0].source_end(), 14);
    assert_eq!(byte_overlaps[0].text(), "銀河");

    let unit_overlaps = document.text_count_ranges()[1].document_text_overlaps();
    assert_eq!(unit_overlaps.len(), 1);
    assert_eq!(unit_overlaps[0].basis(), TextCountRangeOverlapBasis::Unit);
    assert_eq!(unit_overlaps[0].source_start(), 5);
    assert_eq!(unit_overlaps[0].source_end(), 7);
    assert_eq!(unit_overlaps[0].text(), "銀河");

    let info = DocumentCore::from_document(document).get_document_info();
    assert!(info.contains("\"documentTextOverlaps\":[{\"basis\":\"byte\""));
    assert!(info.contains("\"documentTextOverlaps\":[{\"basis\":\"unit\""));
}

#[test]
#[cfg(feature = "rendering")]
fn parser_maps_text_count_ranges_to_control_range_overlaps() {
    let position_table = text_count_table_fixture_with_ranges(&[(10, 14), (5, 7)]);
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_with_control_boundary()),
        (
            rjtd_core::document_text_position::DOCUMENT_TEXT_POSITION_TABLES_PATH,
            &position_table,
        ),
    ]);
    let document = parse_document(&bytes).unwrap();

    let first = document.text_count_ranges()[0].control_range_overlaps();
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].basis(), TextCountRangeOverlapBasis::Byte);
    assert_eq!(first[0].delimiter_code(), 0x001c);
    assert_eq!(first[0].range_count(), 1);
    assert_eq!(first[0].first_range_index(), 0);
    assert_eq!(first[0].last_range_index(), 0);
    assert_eq!(first[0].source_start(), 10);
    assert_eq!(first[0].source_end(), 14);
    assert_eq!(first[1].basis(), TextCountRangeOverlapBasis::Unit);
    assert_eq!(first[1].delimiter_code(), 0x001c);
    assert_eq!(first[1].source_start(), 8);
    assert_eq!(first[1].source_end(), 11);

    let second = document.text_count_ranges()[1].control_range_overlaps();
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].basis(), TextCountRangeOverlapBasis::Unit);
    assert_eq!(second[0].delimiter_code(), 0x001c);
    assert_eq!(second[0].first_range_index(), 0);

    let candidates = document.text_boundary_candidates();
    assert_eq!(candidates.len(), 3);
    assert_eq!(candidates[0].index(), 0);
    assert_eq!(candidates[0].kind(), "controlDelimitedTextCountRange");
    assert_eq!(candidates[0].text_count_range_index(), 0);
    assert_eq!(candidates[0].basis(), TextCountRangeOverlapBasis::Byte);
    assert_eq!(candidates[0].delimiter_code(), 0x001c);
    assert_eq!(candidates[0].interval_count(), 1);
    assert_eq!(candidates[0].first_interval_index(), 0);
    assert_eq!(candidates[0].last_interval_index(), 0);
    assert_eq!(candidates[0].source_start(), 10);
    assert_eq!(candidates[0].source_end(), 14);

    let info = DocumentCore::from_document(document).get_document_info();
    assert!(info.contains("\"controlRangeOverlaps\":[{\"basis\":\"byte\""));
    assert!(info.contains("\"delimiterCodeHex\":\"0x001c\""));
    assert!(info.contains("\"rangeCount\":1"));
    assert!(info.contains("\"textBoundaryCandidateCount\":3"));
    assert!(info.contains("\"textBoundaryCandidates\":[{\"index\":0"));
    assert!(info.contains("\"kind\":\"controlDelimitedTextCountRange\""));
    assert!(info.contains("\"textCountRangeIndex\":0"));
    assert!(info.contains("\"intervalCount\":1"));
    assert!(info.contains("\"decoded\":false"));
}

#[test]
#[cfg(feature = "rendering")]
fn parser_preserves_layout_validated_paragraph_boundary_candidates() {
    let position_table = text_count_table_fixture_with_ranges(&[(9, 12)]);
    let line_mark = line_mark_words_0_to_20();
    let page_mark = page_mark_fields_0_to_20();
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_with_control_boundary()),
        (
            rjtd_core::document_text_position::DOCUMENT_TEXT_POSITION_TABLES_PATH,
            &position_table,
        ),
        ("/LineMark", &line_mark),
        ("/PageMark", &page_mark),
    ]);
    let document = parse_document(&bytes).unwrap();

    assert_eq!(document.text_paragraph_boundary_candidates().len(), 1);
    let candidate = &document.text_paragraph_boundary_candidates()[0];
    assert_eq!(candidate.index(), 0);
    assert_eq!(candidate.kind(), "layoutValidatedTextBoundaryCandidate");
    assert_eq!(candidate.text_count_range_index(), 0);
    assert_eq!(candidate.source_start(), 8);
    assert_eq!(candidate.source_end(), 11);
    assert_eq!(candidate.text_count_range_span(), 3);
    assert_eq!(candidate.line_word_evidence().target(), "line-word-value");
    assert_eq!(candidate.line_word_evidence().base(), "unit");
    assert_eq!(candidate.line_word_evidence().delta(), 0);
    assert_eq!(candidate.page_field_evidence().target(), "page-be32-field");
    assert_eq!(candidate.page_field_evidence().base(), "unit");
    assert_eq!(candidate.page_field_evidence().delta(), 0);

    let core = DocumentCore::from_document(document);
    let info = core.get_document_info();
    assert!(info.contains("\"textParagraphBoundaryCandidateCount\":1"));
    assert!(info.contains("\"textParagraphBoundaryCandidates\":[{\"index\":0"));
    assert!(info.contains("\"textBoundaryCandidateIndex\":1"));
    assert!(info.contains("\"textCountRangeSpan\":3"));
    assert!(info.contains("\"target\":\"line-word-value\""));
    assert!(info.contains("\"target\":\"page-be32-field\""));
    assert!(info.contains("\"decoded\":false"));
    assert!(
        core.get_validation_warnings()
            .contains("\"kind\":\"JtdTextParagraphBoundaryCandidateDiagnosticOnly\"")
    );
}

#[test]
fn parser_preserves_observed_style_streams_as_unknown_styles() {
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (rjtd_core::style_stream::TEXT_LAYOUT_STYLE_PATH, &[1, 2, 3]),
        (rjtd_core::style_stream::DOCUMENT_EDIT_STYLES_PATH, &[4, 5]),
    ]);
    let document = parse_document(&bytes).unwrap();

    assert_eq!(document.unknown_styles().len(), 2);
    assert_eq!(
        document.unknown_styles()[0].name(),
        Some(rjtd_core::style_stream::DOCUMENT_EDIT_STYLES_PATH)
    );
    assert_eq!(document.unknown_styles()[0].payload(), &[4, 5]);
    assert_eq!(
        document.unknown_styles()[1].name(),
        Some(rjtd_core::style_stream::TEXT_LAYOUT_STYLE_PATH)
    );
    assert_eq!(document.unknown_styles()[1].payload(), &[1, 2, 3]);
}

#[test]
#[cfg(feature = "rendering")]
fn document_core_reports_preserved_style_stream_sources() {
    let ssmg_style = ssmg_style_fixture();
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (rjtd_core::style_stream::TEXT_LAYOUT_STYLE_PATH, &ssmg_style),
    ]);
    let core = DocumentCore::from_bytes(&bytes).unwrap();

    let document_info = core.get_document_info();
    assert!(document_info.contains("\"styleStreamCount\":1"));
    assert!(document_info.contains("\"textCountRangeCount\":0"));
    assert!(document_info.contains("\"styleCandidateCount\":0"));
    assert!(document_info.contains("\"styleCandidateNames\":[]"));
    assert!(document_info.contains("\"name\":\"/TextLayoutStyle\""));
    assert!(document_info.contains("\"size\":24"));
    assert!(document_info.contains("\"family\":\"ssmg\""));
    assert!(document_info.contains("\"headerU32Be\":[28,256,32]"));
    assert!(document_info.contains("\"recordLayout\":\"none\""));
    assert!(document_info.contains("\"recordCount\":0"));

    let style_list = core.get_style_list();
    assert!(style_list.contains("\"sourceStreamCount\":1"));

    let style_detail = core.get_style_detail(0).unwrap();
    assert!(style_detail.contains("\"decoded\":false"));
    assert!(style_detail.contains("\"sourceStreams\":["));
    assert!(style_detail.contains("\"name\":\"/TextLayoutStyle\""));
    assert!(style_detail.contains("\"headerU16Be\":[1,2]"));
    assert!(style_detail.contains("\"records\":[]"));
}

#[test]
#[cfg(feature = "rendering")]
fn document_core_reports_preserved_style_subrecords() {
    let page_style = ssmg_page_layout_style_with_subrecords_fixture();
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (rjtd_core::style_stream::PAGE_LAYOUT_STYLE_PATH, &page_style),
    ]);
    let core = DocumentCore::from_bytes(&bytes).unwrap();

    let document_info = core.get_document_info();
    assert!(document_info.contains("\"name\":\"/PageLayoutStyle\""));
    assert!(document_info.contains("\"recordCount\":1"));
    assert!(document_info.contains("\"subrecordCount\":6"));
    assert!(document_info.contains("\"codeHex\":\"0x3105\""));
    assert!(document_info.contains("\"codeHex\":\"0x3205\""));
    assert!(document_info.contains("\"codeHex\":\"0x3305\""));
    assert!(document_info.contains("\"payloadHex\":\"0400\""));
    assert!(document_info.contains("\"decoded\":false"));
}

#[test]
#[cfg(feature = "rendering")]
fn document_core_reports_text_style_label_candidates() {
    let ssmg_style = ssmg_style_with_label_fixture("本文");
    let bytes = cfb_with_streams(&[
        ("/DocumentText", &document_text_fixture()),
        (rjtd_core::style_stream::TEXT_LAYOUT_STYLE_PATH, &ssmg_style),
    ]);
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();

    let document_info = core.get_document_info();
    assert!(document_info.contains("\"styleCandidateCount\":1"));
    assert!(document_info.contains("\"styleCandidateNames\":[\"本文\"]"));

    let style_list = core.get_style_list();
    assert!(style_list.contains("\"candidateCount\":1"));
    assert!(style_list.contains("\"id\":1"));
    assert!(style_list.contains("\"name\":\"本文\""));
    assert!(style_list.contains("\"jtdCandidate\":true"));
    assert!(style_list.contains("\"sourceStream\":\"/TextLayoutStyle\""));
    assert!(style_list.contains("\"sourceOffset\":276"));
    assert!(style_list.contains("\"sourceCodeHex\":\"0x5555\""));

    let style_detail = core.get_style_detail(1).unwrap();
    assert!(style_detail.contains("\"name\":\"本文\""));
    assert!(style_detail.contains("\"decoded\":false"));
    assert!(style_detail.contains("\"charProps\":"));
    assert!(style_detail.contains("\"paraProps\":"));
    assert_eq!(
        core.get_style_at(0, 0).unwrap(),
        "{\"id\":0,\"name\":\"Normal\"}"
    );

    let applied = core.apply_style(0, 0, 1).unwrap();
    assert!(applied.contains("\"ok\":true"));
    assert!(applied.contains("\"decoded\":false"));
    assert!(applied.contains("\"styleId\":1"));

    let style_at = core.get_style_at(0, 0).unwrap();
    assert!(style_at.contains("\"id\":1"));
    assert!(style_at.contains("\"name\":\"本文\""));
    assert!(style_at.contains("\"jtdCandidate\":true"));

    let first_paragraph = match &core.document().blocks()[0] {
        Block::Paragraph(paragraph) => paragraph,
        Block::Unknown(_) => panic!("expected first block to be a paragraph"),
    };
    assert_eq!(first_paragraph.style().map(StyleRef::id), Some("1"));

    core.split_paragraph(0, 0, 1).unwrap();
    let split_style = core.get_style_at(0, 1).unwrap();
    assert!(split_style.contains("\"id\":1"));
    assert!(split_style.contains("\"name\":\"本文\""));

    assert_eq!(core.apply_style(0, 1, 0).unwrap(), "{\"ok\":true}");
    assert_eq!(
        core.get_style_at(0, 1).unwrap(),
        "{\"id\":0,\"name\":\"Normal\"}"
    );
}

pub(super) fn document_text_fixture() -> Vec<u8> {
    document_text_fixture_for("銀河")
}

#[test]
#[cfg(feature = "rendering")]
fn horizontal_ruby_anchors_and_side_follow_the_paired_selector() {
    for (base, reading, anchor) in [
        (1, 0x80, "start"),
        (3, 0x82, "middle"),
        (9, 0x88, "middle"),
        (0x11, 0x90, "end"),
    ] {
        for side in [0, 0x800] {
            let raw = ruby_with_selectors(base, reading + side);
            let doc = parse_document(&cfb_with_document_text(raw)).unwrap();
            let core = DocumentCore::from_document(doc);
            let svg = core.render_page_svg(0).unwrap();
            let run = |class: &str| {
                svg.split("<text ")
                    .find(|r| r.starts_with(class))
                    .unwrap()
                    .split('>')
                    .next()
                    .unwrap()
            };
            let ruby = run("class=\"rjtd-ruby\"");
            assert!(ruby.contains(&format!("text-anchor=\"{anchor}\"")));
            let y = |tag: &str| {
                tag.split(" y=\"")
                    .nth(1)
                    .unwrap()
                    .split('"')
                    .next()
                    .unwrap()
                    .parse::<f32>()
                    .unwrap()
            };
            let base_y = y(run("class=\"rjtd-text\""));
            assert!(if side == 0 {
                y(ruby) < base_y
            } else {
                y(ruby) > base_y
            });
            assert_eq!(svg.matches(">ごご</text>").count(), 1);
            let layer = core.get_page_layer_tree(0).unwrap();
            assert!(layer.contains(&format!(
                "\"rubySelector\":{},\"rubyGeometryDecoded\":false",
                reading + side
            )));
        }
    }
}

#[test]
#[cfg(feature = "rendering")]
fn a_break_after_ruby_stays_after_its_visible_base() {
    let mut raw = ruby_with_selectors(9, 0x888);
    let before_suffix = raw.len() - "の授業".encode_utf16().count() * 2;
    raw.splice(before_suffix..before_suffix, [0, 12, 0, 31]);
    let doc = parse_document(&cfb_with_document_text(raw)).unwrap();
    assert_eq!(projected_page_breaks(&doc).get(&0), Some(&vec![4]));
    let core = DocumentCore::from_document(doc);
    assert_eq!(core.page_count(), 2);
    assert_eq!(core.page_text_lines(0).unwrap()[0].text(), "一、午后");
    assert_eq!(core.page_text_lines(1).unwrap()[0].text(), "の授業");
    assert!(core.render_page_svg(0).unwrap().contains(">ごご</text>"));
    assert!(!core.render_page_svg(1).unwrap().contains(">ごご</text>"));
}

#[test]
#[cfg(feature = "rendering")]
fn fallback_latin_wrap_preserves_text_and_preflight_offsets() {
    let layout = PageLayout::default();
    let mode = WritingMode::Horizontal;
    for (c, columns) in [('W', 44), ('&', 44), ('i', 82), ('字', 41)] {
        let body = c.to_string().repeat(2000);
        let doc =
            parse_document(&cfb_with_document_text(document_text_fixture_for(&body))).unwrap();
        let pages = paginate_document_text(&doc, layout, mode);
        let shape = page_construction_shape(&doc, layout, mode).unwrap();
        assert_eq!(pages[0][0].char_end(), columns);
        assert_eq!(pages[0][1].char_start(), columns);
        assert_eq!(shape.pages, pages.len());
        assert_eq!(shape.lines, pages.iter().map(Vec::len).sum());
        assert_eq!(
            pages
                .iter()
                .flatten()
                .map(PageTextLine::text)
                .collect::<String>(),
            body
        );
    }
}

#[test]
#[cfg(feature = "rendering")]
fn trailing_line_and_page_controls_do_not_create_an_extra_page() {
    let mode = WritingMode::Horizontal;
    let layout = PageLayout::default();
    // Use a narrow letter so the grid, not the width guard, fills a page.
    let full = "i".repeat(layout.lines_per_page(mode) * layout.wrap_columns(mode));
    for body in ["本文", full.as_str()] {
        for suffix in ["\n\n", "\r\n", "\u{c}", "\u{c}\u{1f}\n", "\u{c}\u{1f}次"] {
            let raw = document_text_fixture_for(&format!("{body}{suffix}"));
            let doc = parse_document(&cfb_with_document_text(raw)).unwrap();
            let pages = paginate_document_text(&doc, layout, mode);
            let shape = page_construction_shape(&doc, layout, mode).unwrap();
            assert_eq!(shape.pages, pages.len());
            assert_eq!(shape.lines, pages.iter().map(Vec::len).sum());
            assert_eq!(pages.len(), if suffix.ends_with('次') { 2 } else { 1 });
            assert_eq!(
                pages[0].iter().map(PageTextLine::text).collect::<String>(),
                body
            );
            if suffix.ends_with('次') {
                assert_eq!(pages[1][0].text(), "次");
            }
        }
    }
}

#[test]
#[cfg(feature = "rendering")]
fn exact_page_fill_trims_only_a_generated_spacer() {
    let mode = WritingMode::Horizontal;
    let layout = PageLayout::default();
    let count = layout.lines_per_page(mode);
    let width = layout.wrap_columns(mode);
    let body = "X".repeat(count * width);
    for (suffix, expected_pages) in [("", 1), ("X", 2)] {
        let document = Document::from_plain_text(&format!("{body}{suffix}"));
        let shape = page_construction_shape(&document, layout, mode).unwrap();
        let pages = paginate_document_text(&document, layout, mode);
        assert_eq!(pages.len(), expected_pages);
        assert_eq!(pages.len(), shape.pages);
        assert_eq!(pages.iter().map(Vec::len).sum::<usize>(), shape.lines);
        assert_eq!(pages[0].len(), count);
    }
    let document = Document::new(
        Metadata::default(),
        vec![
            Block::Paragraph(Paragraph::from_text(body)),
            Block::Paragraph(Paragraph::from_text("")),
        ],
    );
    let pages = paginate_document_text(&document, layout, mode);
    assert_eq!(pages.len(), 2);
    assert!(
        pages[1]
            .iter()
            .any(|line| line.paragraph_index() == Some(1))
    );
    let shape = page_construction_shape(&document, layout, mode).unwrap();
    assert_eq!(shape.pages, 2);
    assert_eq!(shape.lines, pages.iter().map(Vec::len).sum());
}

#[test]
#[cfg(feature = "rendering")]
fn page_output_preflight_matches_standard_pagination_shape() {
    let documents = [
        Document::from_plain_text(""),
        Document::from_plain_text("single line"),
        Document::from_plain_text("first\n\nthird"),
        Document::from_plain_text(&"x".repeat(200)),
    ];

    for document in documents {
        let pages =
            paginate_document_text(&document, PageLayout::default(), WritingMode::Horizontal);
        let shape =
            page_output_shape(&document, PageLayout::default(), WritingMode::Horizontal).unwrap();
        assert_eq!(shape.pages, pages.len());
        assert_eq!(shape.lines, pages.iter().map(Vec::len).sum());
    }
}

#[test]
#[cfg(feature = "rendering")]
fn front_matter_projection_preflight_reserves_additional_page_headroom() {
    let document = Document::from_plain_text(
        "宮沢賢治 銀河鉄道の夜\n目次\n第一章\n銀河鉄道の夜\n一、午后の授業\n本文",
    );
    let normal =
        page_output_shape(&document, PageLayout::default(), WritingMode::VerticalRl).unwrap();
    let construction =
        page_construction_shape(&document, PageLayout::default(), WritingMode::VerticalRl).unwrap();

    assert_eq!(
        ginga_front_matter_indices_in_document(&document),
        ginga_front_matter_indices(&document_paragraph_texts(&document))
    );
    assert!(construction.pages > normal.pages);
    assert!(construction.lines > normal.lines);
}

#[test]
#[cfg(feature = "rendering")]
fn front_matter_projection_does_not_charge_characters_as_pages() {
    let text = format!(
        "宮沢賢治 銀河鉄道の夜\n目次\n第一章\n銀河鉄道の夜\n一、午后の授業\n{}",
        "本".repeat(17_000)
    );
    let core = DocumentCore::from_document_with_limits(
        Document::from_plain_text(&text),
        ParseLimits::DEFAULT,
    )
    .unwrap();

    assert_eq!(core.writing_mode(), WritingMode::VerticalRl);
    assert!(core.page_count() < 1_000);
}

pub(super) fn document_text_fixture_for(text: &str) -> Vec<u8> {
    let mut bytes = b"SsmgV.01".to_vec();
    bytes.extend_from_slice(&[0x00, 0x1f]);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    bytes
}

#[cfg(feature = "rendering")]
pub(super) fn font_stream_fixture(entries: &[(u16, &str, usize)]) -> Vec<u8> {
    let mut bytes = b"FontV.01".to_vec();
    bytes.extend_from_slice(&(entries.len() as u16).to_be_bytes());
    for (id, name, suffix_len) in entries {
        bytes.extend_from_slice(&font_entry_fixture(*id, name, *suffix_len));
    }
    bytes
}

#[cfg(feature = "rendering")]
pub(super) fn font_entry_fixture(id: u16, name: &str, suffix_len: usize) -> Vec<u8> {
    let mut entry = vec![0; 30];
    entry[0..2].copy_from_slice(&id.to_be_bytes());
    entry[20..22].copy_from_slice(&0x0190u16.to_be_bytes());
    for unit in name.encode_utf16() {
        entry.extend_from_slice(&unit.to_be_bytes());
    }
    entry.extend_from_slice(&[0, 0]);
    entry.resize(entry.len() + suffix_len, 0);
    entry
}

#[cfg(feature = "rendering")]
pub(super) fn document_text_with_control_boundary() -> Vec<u8> {
    let mut bytes = b"SsmgV.01".to_vec();
    extend_units(
        &mut bytes,
        &[
            0x001f, 0x9280, 0x6cb3, 0x001c, 0x001f, 0x9244, 0x9053, 0x000a,
        ],
    );
    bytes
}

#[cfg(feature = "rendering")]
pub(super) fn document_text_with_page_break() -> Vec<u8> {
    let mut bytes = b"SsmgV.01".to_vec();
    extend_units(&mut bytes, &[0x001f]);
    for unit in "銀河鉄道の夜\t\t\t\t宮沢 賢治".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    extend_units(&mut bytes, &[DOCUMENT_TEXT_PAGE_BREAK_CONTROL, 0x001f]);
    for unit in "目次".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    bytes
}

#[cfg(feature = "rendering")]
pub(super) fn document_text_with_two_row_control_table() -> Vec<u8> {
    let mut bytes = b"SsmgV.01".to_vec();
    extend_units(&mut bytes, &[0x001f]);
    append_sparse_table_row(&mut bytes, &["R01C01", "R01C02", "R01C03"]);
    append_sparse_table_row(&mut bytes, &["R02C01", "R02C02", "R02C03"]);
    bytes
}

pub(super) fn layout_box_text_plain_block_fixture(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().collect::<Vec<_>>();
    let mut bytes = b"SsmgV.01".to_vec();
    bytes.resize(20, 0);
    bytes.extend_from_slice(LAYOUT_BOX_TEXT_MAGIC);
    bytes.extend_from_slice(&(units.len() as u32).to_be_bytes());
    for unit in units {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    bytes
}

pub(super) fn layout_box_text_position_tables_fixture() -> Vec<u8> {
    let mut bytes = b"SsmgV.01".to_vec();
    bytes.resize(20, 0);
    bytes.extend_from_slice(b"TCntV.01");
    bytes.resize(280, 0);
    bytes
}

pub(super) fn layout_box_record_fixture(x_pt: u16, y_pt: u16, width_pt: u16) -> Vec<u8> {
    let mut bytes = vec![0; 128];
    bytes[0..LAYOUT_BOX_RECORD_PREFIX.len()].copy_from_slice(LAYOUT_BOX_RECORD_PREFIX);
    bytes[LAYOUT_BOX_RECORD_ORIGIN_FIELD_OFFSET..LAYOUT_BOX_RECORD_ORIGIN_FIELD_OFFSET + 2]
        .copy_from_slice(&41u16.to_be_bytes());
    bytes[LAYOUT_BOX_RECORD_X_FIELD_OFFSET..LAYOUT_BOX_RECORD_X_FIELD_OFFSET + 2]
        .copy_from_slice(&x_pt.to_be_bytes());
    bytes[LAYOUT_BOX_RECORD_Y_FIELD_OFFSET..LAYOUT_BOX_RECORD_Y_FIELD_OFFSET + 2]
        .copy_from_slice(&y_pt.to_be_bytes());
    bytes[LAYOUT_BOX_RECORD_WIDTH_FIELD_OFFSET..LAYOUT_BOX_RECORD_WIDTH_FIELD_OFFSET + 2]
        .copy_from_slice(&width_pt.to_be_bytes());
    bytes
}

#[cfg(feature = "rendering")]
pub(super) fn document_view_styles_page_size_fixture(
    width_mm100: u32,
    height_mm100: u32,
) -> Vec<u8> {
    let mut bytes = vec![0; 32];
    bytes[0..4].copy_from_slice(&0x0001_0002_u32.to_be_bytes());
    bytes[4..8].copy_from_slice(&0x1000_0000_u32.to_be_bytes());
    bytes[8..12].copy_from_slice(&0x040e_1001_u32.to_be_bytes());
    bytes[12..16].copy_from_slice(&0x010a_0600_u32.to_be_bytes());
    bytes[16..20].copy_from_slice(&(width_mm100 << 8).to_be_bytes());
    bytes[20..24].copy_from_slice(&((height_mm100 << 8) | 0x04).to_be_bytes());
    bytes
}

#[cfg(feature = "rendering")]
pub(super) fn page_layout_style_page_size_fixture(width_mm100: u32, height_mm100: u32) -> Vec<u8> {
    let mut bytes = ssmg_style_fixture();
    bytes.resize(0x114, 0);
    let mut payload = Vec::new();
    payload.extend_from_slice(&0u16.to_be_bytes());
    payload.extend_from_slice(&[0, 0]);
    let mut page_size_payload = vec![0; PAGE_LAYOUT_STYLE_PAGE_SIZE_HEIGHT_OFFSET + 4];
    page_size_payload
        [PAGE_LAYOUT_STYLE_PAGE_SIZE_WIDTH_OFFSET..PAGE_LAYOUT_STYLE_PAGE_SIZE_WIDTH_OFFSET + 4]
        .copy_from_slice(&(width_mm100 << 8).to_be_bytes());
    page_size_payload
        [PAGE_LAYOUT_STYLE_PAGE_SIZE_HEIGHT_OFFSET..PAGE_LAYOUT_STYLE_PAGE_SIZE_HEIGHT_OFFSET + 4]
        .copy_from_slice(&((height_mm100 << 8) | 0x04).to_be_bytes());
    payload.extend_from_slice(&PAGE_LAYOUT_STYLE_PAGE_SIZE_SUBRECORD_CODE.to_be_bytes());
    payload.extend_from_slice(&(page_size_payload.len() as u16).to_be_bytes());
    payload.extend_from_slice(&page_size_payload);
    for code in [0x4002u16, 0x4006] {
        payload.extend_from_slice(&code.to_be_bytes());
        payload.extend_from_slice(&1u16.to_be_bytes());
        payload.push(0);
    }

    bytes.extend_from_slice(&PAGE_LAYOUT_STYLE_RECORD_CODE.to_be_bytes());
    bytes.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    bytes.extend_from_slice(&payload);
    bytes
}

#[cfg(feature = "rendering")]
pub(super) fn text_count_table_fixture() -> Vec<u8> {
    text_count_table_fixture_with_ranges(&[(0x1234, 0x1250), (0x2000, 0x2400)])
}

#[cfg(feature = "rendering")]
pub(super) fn text_count_table_fixture_with_ranges(entries: &[(u32, u32)]) -> Vec<u8> {
    let mut bytes = b"SsmgV.01".to_vec();
    bytes.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]);
    bytes.extend_from_slice(&[0x00, 0x00, 0x01, 0x00]);
    bytes.extend_from_slice(&[0x00, 0x00, 0x00, 0x01]);
    bytes.extend_from_slice(b"TCntV.01");
    bytes.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
    bytes.extend_from_slice(&(entries.len() as u16).to_be_bytes());
    bytes.extend_from_slice(&[0x00, 0x24]);
    for (index, (start, end)) in entries.iter().enumerate() {
        let mut entry = [0; 29];
        entry[0..4].copy_from_slice(&start.to_be_bytes());
        entry[4..8].copy_from_slice(&end.to_be_bytes());
        entry[8..12].copy_from_slice(&[0x01 + index as u8, 0x01 + index as u8, 0x00, 0x05]);
        bytes.extend_from_slice(&entry);
    }
    bytes
}

#[cfg(feature = "rendering")]
pub(super) fn ssmg_style_fixture() -> Vec<u8> {
    vec![
        b'S', b's', b'm', b'g', b'V', b'.', b'0', b'1', 0, 0, 0, 0x1c, 0, 0, 1, 0, 0, 0, 0, 0x20,
        0, 1, 0, 2,
    ]
}

#[cfg(feature = "rendering")]
pub(super) fn ssmg_style_with_label_fixture(label: &str) -> Vec<u8> {
    let mut bytes = ssmg_style_fixture();
    bytes.resize(0x114, 0);
    let label_units = label.encode_utf16().collect::<Vec<_>>();
    let payload_len = 2 + label_units.len() * 2;
    bytes.extend_from_slice(&0x5555u16.to_be_bytes());
    bytes.extend_from_slice(&(payload_len as u16).to_be_bytes());
    bytes.extend_from_slice(&(label_units.len() as u16).to_be_bytes());
    for unit in label_units {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    bytes
}

#[cfg(feature = "rendering")]
pub(super) fn ssmg_page_layout_style_with_subrecords_fixture() -> Vec<u8> {
    let mut bytes = ssmg_style_fixture();
    bytes.resize(0x114, 0);
    let label_units = "ページ".encode_utf16().collect::<Vec<_>>();
    let mut payload = Vec::new();
    payload.extend_from_slice(&(label_units.len() as u16).to_be_bytes());
    for unit in label_units {
        payload.extend_from_slice(&unit.to_be_bytes());
    }
    payload.extend_from_slice(&[0, 0]);
    payload.extend_from_slice(&[0x31, 0x04, 0, 1, 0xaa]);
    payload.extend_from_slice(&[0x31, 0x05, 0, 2, 0x04, 0x00]);
    payload.extend_from_slice(&[0x31, 0x06, 0, 1, 0xbb]);
    payload.extend_from_slice(&[0x31, 0x07, 0, 1, 0xcc]);
    payload.extend_from_slice(&[0x32, 0x05, 0, 2, 0x04, 0x00]);
    payload.extend_from_slice(&[0x33, 0x05, 0, 2, 0x04, 0x00]);

    bytes.extend_from_slice(&0x4444u16.to_be_bytes());
    bytes.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    bytes.extend_from_slice(&payload);
    bytes
}

#[cfg(feature = "rendering")]
pub(super) fn auto_text_info_fixture(text: &str) -> Vec<u8> {
    let mut bytes = b"SsmgV.01".to_vec();
    bytes.resize(84, 0);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    bytes
}

pub(super) fn document_text_with_inline() -> Vec<u8> {
    let mut bytes = vec![0x00, 0x1f];
    for unit in "一、".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    extend_units(
        &mut bytes,
        &[0x001c, 0x0001, 0x0007, 0x0000, 0x0000, 0x0003, 0x001d],
    );
    for unit in "午后".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    extend_units(&mut bytes, &[0x001e, 0x0005, 0x0000, 0x0001, 0x001f]);
    for unit in "の授業\n二、".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    bytes
}

pub(super) fn document_text_with_skipped_inline() -> Vec<u8> {
    let mut bytes = b"SsmgV.01".to_vec();
    bytes.extend_from_slice(&[0x00, 0x1f]);
    for unit in "本文".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    extend_units(
        &mut bytes,
        &[0x001c, 0x0001, 0x0007, 0x0000, 0x0001, 0x0082, 0x001d],
    );
    for unit in "ふりがな".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    extend_units(&mut bytes, &[0x001e]);
    bytes
}

pub(super) fn document_text_with_ruby() -> Vec<u8> {
    ruby_with_selectors(3, 0x82)
}

fn ruby_with_selectors(base: u16, reading: u16) -> Vec<u8> {
    let mut bytes = vec![0x00, 0x1f];
    for unit in "一、".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    extend_units(
        &mut bytes,
        &[0x001c, 0x0001, 0x0007, 0x0000, 0x0000, base, 0x001d],
    );
    for unit in "午后".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    extend_units(&mut bytes, &[0x001e, 0x0005, 0x0000, 0x0001, 0x001f]);
    extend_units(
        &mut bytes,
        &[0x001c, 0x0001, 0x0007, 0x0000, 0x0001, reading, 0x001d],
    );
    for unit in "ごご".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    extend_units(&mut bytes, &[0x001e, 0x0005, 0x0000, 0x0001, 0x001f]);
    for unit in "の授業".encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    bytes
}

pub(super) fn assert_text_inline(inline: &Inline, expected: &str) {
    match inline {
        Inline::Text(text) => assert_eq!(text.text(), expected),
        Inline::Ruby(_) => panic!("expected text inline"),
        Inline::Unknown(_) => panic!("expected text inline"),
    }
}

pub(super) fn assert_ruby_inline(inline: &Inline, expected_base: &str, expected_annotation: &str) {
    match inline {
        Inline::Ruby(ruby) => {
            assert_eq!(ruby.base_text(), expected_base);
            assert_eq!(ruby.annotation_text(), expected_annotation);
            assert_eq!(
                ruby.annotation_source().source().tag(),
                Some(DOCUMENT_TEXT_INLINE_START_TAG)
            );
            assert!(!ruby.annotation_source().payload().is_empty());
        }
        Inline::Text(_) => panic!("expected ruby inline"),
        Inline::Unknown(_) => panic!("expected ruby inline"),
    }
}

#[cfg(feature = "rendering")]
pub(super) fn cfb_with_document_text(payload: Vec<u8>) -> Vec<u8> {
    cfb_with_streams(&[("/DocumentText", &payload)])
}

#[cfg(feature = "rendering")]
mod fallback_pages {
    use super::*;

    fn marked(text: &str, split: u16) -> Document {
        marked_pages(text, &[split], 0x0909)
    }

    fn marked_pages(text: &str, splits: &[u16], version: u16) -> Document {
        let mut doc = paragraph_break_fixture(text, &[], "");
        let count = splits.len() as u32 + 1;
        let words = |xs: &[u32]| xs.iter().flat_map(|w| w.to_be_bytes()).collect::<Vec<_>>();
        let mut line = version.to_be_bytes().to_vec();
        line.extend(words(&[1, count + 1, count + 1, count]));
        let mut page = words(&[count, 16, count - 1]);
        let mut paper = words(&[count, 12, count - 1]);
        let end = text.encode_utf16().count() as u16 + 1;
        let mut prev = 0;
        for (i, cut) in splits.iter().copied().chain([end]).enumerate() {
            line.extend((cut - prev).to_be_bytes());
            line.extend(3u16.to_be_bytes());
            prev = cut;
            let i = i as u32;
            page.extend(words(&[i, 0x10000, i, i]));
            paper.extend(words(&[i, 0x10010]));
        }
        line.extend(0u16.wrapping_sub(end + 1).to_be_bytes());
        line.extend(2u16.to_be_bytes());
        for (name, bytes) in [
            ("/LineMark", line),
            ("/PageMark", page),
            ("/PaperMark", paper),
        ] {
            doc.push_raw_stream(RawStream::new(name, bytes));
        }
        doc
    }

    #[test]
    fn recorded_rows_keep_hard_page_cuts_and_return_to_measured_wrap() {
        let para = Paragraph::from_text("ABCDEFXYZ");
        let rows = [
            GridRow {
                start: 0,
                end: 3,
                top: 0,
            },
            GridRow {
                start: 3,
                end: 6,
                top: 600,
            },
        ];
        let breaks = |cuts: &[usize]| {
            LineWrap::grid(2)
                .grid_chars(&para, cuts, &rows)
                .enumerate()
                .filter_map(|(i, (_, start))| start.then_some(i))
                .collect::<Vec<_>>()
        };
        assert_eq!(breaks(&[6]), vec![3, 8]);
        assert_eq!(breaks(&[3, 6]), vec![8]);
    }

    #[test]
    fn natural_overflow_consumes_only_the_redundant_soft_cut() {
        let mode = WritingMode::Horizontal;
        let layout = PageLayout::default();
        let capacity = layout.lines_per_page(mode);
        let mut text = "A\n".repeat(capacity + 1);
        let first = text.len() as u16;
        text.push_str("B\nC");
        let doc = marked_pages(&text, &[first, first + 2], 0x0909);
        let cuts = plan(&doc).0;
        assert_eq!(cuts, BTreeMap::from([(capacity + 1, vec![1])]));
        let pages = paginate_document_text(&doc, layout, mode);
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[0].len(), capacity);
        assert_eq!(
            pages[1].iter().map(PageTextLine::text).collect::<Vec<_>>(),
            ["A", "B"]
        );
        assert_eq!(pages[2][0].text(), "C");
        let shape = page_output_shape(&doc, layout, mode).unwrap();
        assert_eq!((shape.pages, shape.lines), (3, capacity + 3));
        assert!(plan(&marked(&text, first)).0.is_empty());
    }

    fn plan(doc: &Document) -> (BTreeMap<usize, Vec<usize>>, bool) {
        let plan = FallbackPlan::resolve(doc, PageLayout::default(), WritingMode::Horizontal);
        (plan.cuts, plan.blank_tail)
    }

    #[test]
    fn fallback_page_starts_are_bound_to_text_and_both_mark_streams() {
        assert_bound_page_starts(marked("A\nB", 2));
        assert_bound_page_starts(marked_pages("A\nB", &[2], 0x0915));
        assert!(plan(&marked_pages("A\nB", &[2], 0x0916)).0.is_empty());
    }

    fn assert_bound_page_starts(doc: Document) {
        let layout = PageLayout::default();
        let mode = WritingMode::Horizontal;
        assert_eq!(plan(&doc).0.get(&0), Some(&vec![1]));
        let pages = paginate_document_text(&doc, layout, mode);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0][0].text(), "A");
        assert_eq!(pages[1][0].text(), "B");
        let shape = page_output_shape(&doc, layout, mode).unwrap();
        assert_eq!((shape.pages, shape.lines), (2, 2));
        assert!(
            FallbackPlan::resolve(&doc, layout, WritingMode::VerticalRl)
                .cuts
                .is_empty()
        );
        for (stream, byte) in [
            ("/LineMark", 5), // Wrong long-header marker.
            ("/LineMark", 8), // Declares more records than the stream holds.
            ("/LineMark", 9),
            ("/LineMark", 25),
            ("/PageMark", 27),
            ("/PageMark", 39),
            ("/PaperMark", 23),
        ] {
            let mut bad = doc.clone();
            let entry = bad
                .raw_streams
                .iter_mut()
                .find(|s| s.name() == stream)
                .unwrap();
            let mut bytes = entry.bytes().to_vec();
            bytes[byte] ^= 1;
            *entry = RawStream::new(stream, bytes);
            assert!(plan(&bad).0.is_empty(), "{stream} {byte}");
        }
        let mut edited = doc;
        let Block::Paragraph(p) = &mut edited.blocks[0] else {
            unreachable!()
        };
        p.set_text("Z");
        assert!(plan(&edited).0.is_empty());
    }

    #[test]
    fn fallback_rejects_half_surrogates_terminal_only_pages_and_overflow() {
        assert!(plan(&marked("A😀B", 2)).0.is_empty());
        assert_eq!(plan(&marked("A😀B", 3)).0.get(&0), Some(&vec![2]));
        assert!(plan(&marked("A\n", 2)).0.is_empty());
        assert!(plan(&marked("A  ", 1)).0.is_empty());
        let mut padding = marked("A\n  ", 2);
        padding.metadata.saved_logical_pages = Some(2);
        assert!(plan(&padding).0.is_empty());
        let mut lines = marked("A\n  \n  ", 2);
        lines.metadata.saved_logical_pages = Some(2);
        assert_eq!(plan(&lines).0.get(&0), Some(&vec![1]));
        assert!(plan(&marked("    ", 2)).0.is_empty());
        let mut long = "A\n".repeat(100);
        long.push('B');
        assert!(plan(&marked(&long, 200)).0.is_empty());
    }

    #[test]
    fn fallback_blank_tail_requires_real_breaks_and_matching_summary() {
        let mut doc = marked("A\n\n", 2);
        assert!(plan(&doc).0.is_empty());
        doc.metadata.saved_logical_pages = Some(2);
        assert!(plan(&doc).1);
        let layout = PageLayout::default();
        let mode = WritingMode::Horizontal;
        let pages = paginate_document_text(&doc, layout, mode);
        let shape = page_output_shape(&doc, layout, mode).unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(shape.pages, pages.len());
        assert_eq!(shape.lines, pages.iter().map(Vec::len).sum());
        assert!(pages[1].iter().all(|l| l.text().is_empty()));
        doc.metadata.saved_logical_pages = Some(3);
        assert!(plan(&doc).0.is_empty());
    }
}
