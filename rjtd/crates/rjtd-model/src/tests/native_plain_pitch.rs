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
        for (kind, selector, text) in [(0, 3, "漢字"), (1, 0x82, reading)] {
            units.extend([0x1c, 1, 7, 0, kind, selector, 0x1d]);
            units.extend(text.encode_utf16());
            units.extend([0x1e, 5, 0, 1, 0x1f]);
        }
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
                    assert!(run.pitch > font);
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
