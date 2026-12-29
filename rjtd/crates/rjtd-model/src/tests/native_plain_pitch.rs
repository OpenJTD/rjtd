use super::support::cfb_with_streams;
use crate::*;

fn fixed_record(pitch: u16) -> Vec<u16> {
    vec![
        0x1c, 0x10, 16, 0, 0x20, 4, 8, pitch, 0, 0, 0xffff, 0, 16, 0, 0x10, 0x1f,
    ]
}

fn document(record: &[u16], vertical: bool) -> Document {
    let mut units = record.to_vec();
    units.extend("ABCDEFGHI\nJKLMNO".encode_utf16());
    saved_rows(
        units,
        vertical,
        &[(19, 3), (3, 0), (4, 0), (3, 0), (4, 0)],
        [8, 1000],
    )
}

fn saved_rows(units: Vec<u16>, vertical: bool, rows: &[(u16, u16)], pitch: [u16; 2]) -> Document {
    let count = units.len() as u32;
    let mut text = vec![0; 32];
    text[..8].copy_from_slice(b"SsmgV.01");
    text[20..28].copy_from_slice(b"TextV.01");
    text[28..32].copy_from_slice(&(units.len() as u32).to_be_bytes());
    for word in units {
        text.extend(word.to_be_bytes());
    }
    text.push(0);
    text.extend(count.to_be_bytes());
    text.push(0xff);
    let mut line = Vec::new();
    let n = rows.len() as u16;
    for word in [0x915_u16, 0, 1, 0, n + 1, 0, n + 1, 0, n]
        .into_iter()
        .chain(rows.iter().flat_map(|&(delta, flags)| [delta, flags]))
        .chain([0xff00, 2])
    {
        line.extend(word.to_be_bytes());
    }
    let mut page = Vec::new();
    for word in [0_u32, 0x10, 0] {
        page.extend(word.to_be_bytes());
    }
    let mut fields = [0_u16; 42];
    fields[2] = 1;
    fields[7] = 39;
    for i in [10, 13, 17, 18, 19] {
        fields[i] = 370;
    }
    fields[14] = 222;
    fields[20..22].copy_from_slice(&pitch);
    for word in fields {
        page.extend(word.to_be_bytes());
    }
    parse_document(&cfb_with_streams(&[
        ("/DocumentText", &text),
        ("/LineMark", &line),
        ("/PageMark", &page),
        (
            DOCUMENT_VIEW_STYLES_PATH,
            &super::native_vertical::view(vertical, false),
        ),
    ]))
    .unwrap()
}

#[test]
fn explicit_fullwidth_origins_require_a_matching_saved_grid() {
    let make = |ch: u16, first| {
        let doc = saved_rows(
            vec![ch; 81],
            false,
            &[(first, 3), (80 - first, 0), (2, 0)],
            [0xff, 592],
        );
        DocumentCore::from_document(doc)
    };
    let core = make(0x3042, 40);
    let svg = core.render_page_svg(0).unwrap();
    let layer = core.get_page_layer_tree(0).unwrap();
    assert!(svg.contains("data-fullwidth-row-candidate=\"true\""));
    assert!(svg.contains("y=\"125.6\""));
    assert!(layer.contains("\"baseline\":125.62"));
    let x = svg
        .split("class=\"rjtd-text\" x=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let positions: Vec<f32> = x.split_whitespace().map(|v| v.parse().unwrap()).collect();
    assert_eq!(positions.len(), 40);
    // This fixture specifies a 210 mm stock and 30 mm margins on both sides.
    let pitch = millimeters_to_css_px(210.0 - 2.0 * 30.0) / 40.0;
    for (i, &position) in positions.iter().enumerate() {
        let expected = millimeters_to_css_px(30.0) + i as f32 * pitch;
        assert!(
            (position - expected).abs() < 0.001,
            "cell {i}: {position} vs {expected}"
        );
    }
    for other in [make(65, 40), make(0x3042, 39)] {
        assert!(
            !other
                .render_page_svg(0)
                .unwrap()
                .contains("data-fullwidth-row-candidate")
        );
    }
}

pub(super) fn ruby_pair(reading: &str) -> Vec<u16> {
    let mut units = Vec::new();
    for (kind, selector, text) in [(0, 3, "漢字"), (1, 0x82, reading)] {
        units.extend([0x1c, 1, 7, 0, kind, selector, 0x1d]);
        units.extend(text.encode_utf16());
        units.extend([0x1e, 5, 0, 1, 0x1f]);
    }
    units
}

#[test]
fn saved_group_ruby_preserves_full_rows_and_rejects_a_split_pair() {
    for (reading, deltas, lengths) in [
        ("よみがなを", [(80, 0x1003), (40, 0), (3, 0)], [39, 40, 2]),
        (
            "よみがなをなが",
            [(37, 3), (81, 0x1000), (7, 0)],
            [37, 38, 6],
        ),
    ] {
        let mut units = vec![0x3042; 37];
        units.extend([0x1c, 0, 12, 0, 5, 0, 517, 512, 12, 0, 0, 0x1f]);
        units.extend(ruby_pair(reading));
        units.extend([0x3044; 42]);
        let doc = saved_rows(units.clone(), false, &deltas, [0xff, 592]);
        let layout = page_layout_with_source_margins(&doc, page_layout_from_document(&doc));
        let pages = paginate_document_text(&doc, layout, WritingMode::Horizontal);
        assert_eq!(
            pages[0]
                .iter()
                .map(|line| line.text().chars().count())
                .collect::<Vec<_>>(),
            lengths
        );
        let font = document_default_font_size_px(&doc).unwrap();
        for line in &pages[0][..2] {
            let fragments = page_text_line_fragments(&doc, line);
            let row = FullwidthRow::fit(line, layout, font, &fragments).unwrap();
            let mut width = 0.0;
            for fragment in fragments {
                let run = row.run(&fragment);
                if fragment.ruby_annotation.is_some() {
                    assert!(run.width >= reading.chars().count() as f32 * font / 2.0);
                    assert!(run.pitch.is_some_and(|pitch| pitch > font));
                }
                width += run.advance;
            }
            assert!((width - layout.body_width_px()).abs() < 0.01);
        }
        let core = DocumentCore::from_document(doc);
        let svg = core.render_page_svg(0).unwrap();
        assert_eq!(svg.matches(&format!(">{reading}</text>")).count(), 1);
        assert!(svg.contains("data-fullwidth-row-candidate=\"true\""));
        let layer = core.get_page_layer_tree(0).unwrap();
        assert!(layer.contains("\"rubySelector\":130,\"rubyGeometryDecoded\":false"));
        assert_eq!(layer.matches("\"rubyText\"").count(), 1);
        let mut split = deltas;
        split[0].0 = 57;
        split[1].0 = deltas[0].0 + deltas[1].0 - 57;
        let doc = saved_rows(units.clone(), false, &split, [0xff, 592]);
        assert!(native_page_line_plan(&doc, layout, WritingMode::Horizontal).is_none());
        let doc = saved_rows(units, true, &deltas, [0xff, 592]);
        assert!(native_page_line_plan(&doc, layout, WritingMode::VerticalRl).is_none());
    }
}

#[test]
fn wrapped_ruby_keeps_the_reading_once_and_the_saved_type_size() {
    // The body is 150 mm wide at 3.70 mm per fullwidth character. A
    // five-character reading needs 2.5 cells, even over a two-cell base.
    for (prefix, line_index) in [(34, 0), (35, 0), (37, 0), (38, 1), (39, 1), (40, 1)] {
        let mut units = vec![0x3042; prefix];
        units.extend(ruby_pair("よみがなを"));
        let core = DocumentCore::from_document(saved_rows(units, false, &[(1, 3)], [0xff, 592]));
        let lines = core.page_text_lines(0).unwrap();
        assert_eq!(lines.len(), line_index + 1);
        assert_eq!(
            lines[0].char_end(),
            if line_index == 0 { prefix + 2 } else { prefix }
        );
        let last = &lines[line_index];
        assert!(last.text().ends_with("漢字"));
        assert_eq!(last.char_end(), prefix + 2);
        let fragments = page_text_line_fragments(&core.document, last);
        let group = fragments.last().unwrap();
        assert_eq!(group.text, "漢字");
        assert_eq!(group.ruby_annotation.as_ref().unwrap().text, "よみがなを");
        assert_eq!(
            lines.iter().map(PageTextLine::text).collect::<String>(),
            format!("{}漢字", "あ".repeat(prefix))
        );
        let svg = core.render_page_svg(0).unwrap();
        let layer = core.get_page_layer_tree(0).unwrap();
        assert!(layer.contains("horizontal-reflow-candidate"));
        assert!(!layer.contains("lineMarkRecordIndex"));
        assert_eq!(svg.matches("class=\"rjtd-ruby\"").count(), 1);
        assert_eq!(svg.matches(">よみがなを</text>").count(), 1);
        assert_eq!(layer.matches("\"rubyText\":\"よみがなを\"").count(), 1);
        assert!(layer.contains("\"fontSize\":13.984"));
        assert!(layer.contains("\"rubyGeometryDecoded\":false"));
    }
}

#[test]
fn split_ruby_preserves_scalar_spans_below_position_and_attached_marks() {
    let mut ruby = RubyAnnotation::new(
        "字𠮷語",
        "か\u{3099}きく",
        0x890,
        UnknownObject::new(UnknownRecordKind::new(Some(0x1d)), vec![]),
    );
    ruby.base_source_span = Some(TextSourceSpan::new(20, 28, 10, 14));
    let paragraph = Paragraph::new(vec![Inline::Ruby(ruby)], None);
    for (i, (text, units, reading)) in [
        ("字", 10..11, "か\u{3099}"),
        ("𠮷", 11..13, "き"),
        ("語", 13..14, "く"),
    ]
    .into_iter()
    .enumerate()
    {
        let pieces = paragraph_line_fragments(&paragraph, 0, i, i + 1);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].text, text);
        let span = pieces[0].source_span.as_ref().unwrap();
        assert_eq!(span.unit_start()..span.unit_end(), units);
        let annotation = pieces[0].ruby_annotation.as_ref().unwrap();
        assert_eq!(annotation.text, reading);
        assert!(annotation.below);
        assert_eq!(annotation.selector, 0x890);
    }
}

#[test]
fn short_ruby_crossing_a_page_is_neither_duplicated_nor_drawn_empty() {
    let layout = PageLayout::default();
    let count = layout.wrap_columns(WritingMode::Horizontal) / 2
        * layout.lines_per_page(WritingMode::Horizontal);
    let ruby = RubyAnnotation::new(
        "上下",
        "う",
        0x80,
        UnknownObject::new(UnknownRecordKind::new(Some(0x1d)), vec![]),
    );
    let paragraph = Paragraph::new(
        vec![
            Inline::Text(TextRun::new("あ".repeat(count - 1), None)),
            Inline::Ruby(ruby),
        ],
        None,
    );
    let core = DocumentCore::from_document(Document::new(
        Metadata::default(),
        vec![Block::Paragraph(paragraph)],
    ));
    assert_eq!(core.page_count(), 2);
    assert_eq!(
        core.page_text_lines(0).unwrap().last().unwrap().char_end(),
        count - 1
    );
    let next = &core.page_text_lines(1).unwrap()[0];
    assert_eq!(next.text(), "上下");
    assert_eq!(next.char_start(), count - 1);
    let first = core.render_page_svg(0).unwrap();
    let second = core.render_page_svg(1).unwrap();
    assert!(!first.contains("class=\"rjtd-ruby\""));
    assert_eq!(second.matches(">う</text>").count(), 1);
}

#[test]
fn plain_fixed_pitch_preserves_source_rows_and_stops_at_paragraph_end() {
    let doc = document(&fixed_record(1000), false);
    let original = doc.clone();
    let layout = page_layout_with_source_margins(&doc, page_layout_from_document(&doc));
    let plan = native_page_line_plan(&doc, layout, WritingMode::Horizontal).unwrap();
    let pages = native_pages_from_plan(&doc, &plan);
    assert_eq!(pages.len(), 1);
    assert_eq!(
        pages[0].iter().map(PageTextLine::text).collect::<Vec<_>>(),
        ["ABC", "DEF", "GHI", "JKL", "MNO"]
    );
    for (record, distance) in [0, 1000, 2000, 3000, 3592].into_iter().enumerate() {
        let (_, top, _) = native_rule_line_placement(&doc, layout, record).unwrap();
        assert!(
            (top - layout.margin_top_px() - hundredth_millimeters_to_css_px(distance)).abs()
                < 0.002
        );
    }
    let core = DocumentCore::from_document(doc);
    let svg = core.render_page_svg(0).unwrap();
    for text in ["ABC", "DEF", "GHI", "JKL", "MNO"] {
        assert_eq!(svg.matches(&format!(">{text}</text>")).count(), 1);
    }
    assert_eq!(
        core.get_page_layer_tree(0)
            .unwrap()
            .matches("\"pageAssignmentCandidate\":true")
            .count(),
        5
    );
    assert_eq!(core.document.raw_streams(), original.raw_streams());
    assert_eq!(core.document.blocks(), original.blocks());
    assert!(matches!(
        DocumentCore::from_document_with_limits(
            original,
            ParseLimits::DEFAULT.with_max_page_lines(4)
        ),
        Err(Error::ResourceLimit {
            resource: "document page lines",
            ..
        })
    ));
}

#[test]
fn plain_fixed_pitch_rejects_unknown_fields_direction_and_lost_source_binding() {
    for (index, value) in [(6, 9), (7, 0), (7, 5001), (8, 1), (9, 1), (10, 0), (14, 0)] {
        let mut words = fixed_record(1000);
        words[index] = value;
        let doc = document(&words, false);
        assert!(
            native_plain_paragraph_fixed_pitch(&doc.document_text_flow().unwrap().events()[0])
                .is_none()
        );
        let layout = page_layout_with_source_margins(&doc, page_layout_from_document(&doc));
        assert!(native_page_line_plan(&doc, layout, WritingMode::Horizontal).is_none());
    }
    let mut doc = document(&fixed_record(1000), true);
    let layout = page_layout_with_source_margins(&doc, page_layout_from_document(&doc));
    assert!(native_page_line_plan(&doc, layout, WritingMode::VerticalRl).is_none());
    doc = document(&fixed_record(1000), false);
    if let Block::Paragraph(first) = &mut doc.blocks[0] {
        *first = Paragraph::from_text("EDITED");
    }
    assert!(native_rule_line_placement(&doc, layout, 1).is_none());
    assert!(native_page_line_plan(&doc, layout, WritingMode::Horizontal).is_none());
}

fn base_with_reading(base: &str, reading: &str) -> Inline {
    Inline::Ruby(RubyAnnotation::new(
        base,
        reading,
        0x82,
        UnknownObject::new(UnknownRecordKind::new(Some(0x1d)), vec![]),
    ))
}

#[test]
fn an_oversized_ruby_base_still_wraps_and_draws_every_reading_unit_once() {
    let layout = PageLayout::default();
    let mode = WritingMode::Horizontal;
    let width = layout.wrap_columns(mode) / 2;
    let base = "漢".repeat(width + 1);
    let reading = "あ".repeat(width) + "い";
    let p = Paragraph::new(vec![base_with_reading(&base, &reading)], None);
    let doc = Document::new(Metadata::default(), vec![Block::Paragraph(p)]);
    let core = DocumentCore::from_document(doc);
    let lines = core.page_text_lines(0).unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].char_end(), width);
    assert_eq!(lines[1].text(), "漢");
    let readings = lines
        .iter()
        .flat_map(|l| page_text_line_fragments(&core.document, l))
        .filter_map(|f| f.ruby_annotation.map(|r| r.text))
        .collect::<Vec<_>>();
    assert_eq!(readings, ["あ".repeat(width), "い".to_string()]);
}

#[test]
fn moving_adjacent_groups_preserves_preflight_and_limits() {
    let mode = WritingMode::Horizontal;
    let layout = PageLayout::default();
    let width = layout.wrap_columns(mode) / 2;
    let p = Paragraph::new(
        vec![
            Inline::Text(TextRun::new("い".repeat(width - 1), None)),
            base_with_reading("𠮷野", "よしの"),
            base_with_reading(&"字".repeat(width - 1), "じ"),
        ],
        None,
    );
    let doc = Document::new(Metadata::default(), vec![Block::Paragraph(p)]);
    let shape = page_construction_shape(&doc, layout, mode).unwrap();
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
    assert_eq!(lines.len(), shape.lines);
    assert_eq!(lines[1].text(), "𠮷野");
    assert_eq!(lines[2].char_start(), width + 1);
}

#[test]
fn a_forced_break_before_ruby_does_not_add_an_empty_page() {
    let control = document(&[], false);
    let layout = page_layout_with_source_margins(&control, page_layout_from_document(&control));
    let width = layout.wrap_columns(WritingMode::Horizontal) / 2;
    let mut units = vec![0x3042; width - 1];
    units.extend([0x000c, 0x001f]);
    units.extend(ruby_pair("かんじ"));
    let doc = saved_rows(units, false, &[(1, 3)], [0xff, 592]);
    assert_eq!(projected_page_breaks(&doc).get(&0), Some(&vec![width - 1]));
    let shape = page_construction_shape(&doc, layout, WritingMode::Horizontal).unwrap();
    assert_eq!((shape.pages, shape.lines), (2, 2));
    let core = DocumentCore::from_document(doc);
    assert_eq!(core.page_count(), 2);
    assert_eq!(core.page_text_lines(1).unwrap()[0].text(), "漢字");
}

#[test]
fn a_page_break_resets_the_width_before_ordinary_text_and_following_ruby() {
    for prefix in [34, 39, 40] {
        let mut units = vec![0x3042; prefix];
        units.extend([0x000c, 0x001f, 0x3044]);
        units.extend(ruby_pair("かんじ"));
        let doc = saved_rows(units, false, &[(1, 3)], [0xff, 592]);
        let layout = page_layout_with_source_margins(&doc, page_layout_from_document(&doc));
        let shape = page_construction_shape(&doc, layout, WritingMode::Horizontal).unwrap();
        assert_eq!((shape.pages, shape.lines), (2, 2), "prefix {prefix}");
        let core = DocumentCore::from_document(doc);
        assert_eq!(core.page_count(), 2);
        let second = core.page_text_lines(1).unwrap();
        assert_eq!(second[0].text(), "い漢字");
        assert_eq!(second[0].char_start(), prefix);
        assert!(
            core.get_page_layer_tree(1)
                .unwrap()
                .contains("horizontal-reflow-candidate")
        );
        assert_eq!(
            core.render_page_svg(1)
                .unwrap()
                .matches(">かんじ</text>")
                .count(),
            1
        );
    }
}

#[test]
fn two_character_base_at_column_40_moves_to_the_next_line() {
    let paragraph = Paragraph::new(
        vec![
            Inline::Text(TextRun::new("あ".repeat(39), None)),
            base_with_reading("漢字", "かんじ"),
            Inline::Text(TextRun::new("。", None)),
        ],
        None,
    );
    let breaks = LineWrap::grid(80)
        .paragraph_chars(&paragraph, &[])
        .enumerate()
        .filter_map(|(i, (_, wrap))| wrap.then_some(i))
        .collect::<Vec<_>>();
    assert_eq!(breaks, [39]);
}
