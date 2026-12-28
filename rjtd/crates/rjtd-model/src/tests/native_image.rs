use super::*;
use crate::*;

fn image_document(mode: NativeImageMode, conflicting_control: bool, truncate: bool) -> Document {
    image_document_with_metrics(mode, conflicting_control, truncate, 1500, 370, 592, 3000)
}

fn image_document_with_metrics(
    mode: NativeImageMode,
    conflicting_control: bool,
    truncate: bool,
    height: u16,
    font_size: u16,
    pitch: u16,
    top: u16,
) -> Document {
    let mut png = std::io::Cursor::new(Vec::new());
    let image = image::RgbImage::from_fn(2, 1, |x, _| {
        image::Rgb(if x == 0 { [255, 0, 0] } else { [0, 0, 255] })
    });
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let mut contents = vec![0; 20];
    contents[16..20].copy_from_slice(&(png.len() as u32).to_le_bytes());
    contents.extend(png);
    contents.extend([0; 44]);
    if truncate {
        contents.truncate(28);
    }
    let inline = mode == NativeImageMode::Inline;
    let mut words = Vec::new();
    if inline {
        words.extend("LEFT ".encode_utf16());
    }
    let object_inline = if conflicting_control { !inline } else { inline };
    words.extend([
        0x1c,
        0,
        14,
        0,
        0x30,
        0xffff,
        if object_inline { 0x107 } else { 0x507 },
        if object_inline { 0x10 } else { 0x12 },
        0,
        0,
        14,
        0,
        0,
        0x1f,
        0x1c,
        1,
        7,
        0,
        0,
        1,
        0x1d,
        2,
        0x1e,
        5,
        0,
        1,
        0x1f,
    ]);
    words.extend(if inline { "RIGHT" } else { "LEFT RIGHT" }.encode_utf16());
    let mut text = vec![0; 32];
    text[..8].copy_from_slice(b"SsmgV.01");
    text[20..28].copy_from_slice(b"TextV.01");
    text[28..32].copy_from_slice(&(words.len() as u32).to_be_bytes());
    for word in &words {
        text.extend(word.to_be_bytes());
    }
    text.push(0);
    text.extend((words.len() as u32).to_be_bytes());
    text.push(0xff);
    let mut frame = vec![0, 1, 0, 4, 0, 2, 0, 1, 1, 1, 0, 4, 0, 0, 0, 1];
    for word in [
        0x102_u16,
        56,
        0,
        0,
        1,
        0,
        1,
        0,
        u16::from(!inline),
        1,
        0,
        0,
        0,
        0,
        1200,
        0,
        0,
        0,
        height * 2,
        0,
        height,
        0,
        200,
        if mode == NativeImageMode::Front { 4 } else { 1 },
        0,
        0,
        4,
        0x304,
        0,
        0,
    ] {
        frame.extend(word.to_be_bytes());
    }
    let mut line = Vec::new();
    for word in [
        0x915_u16,
        0,
        1,
        0,
        2,
        0,
        2,
        0,
        1,
        words.len() as u16 + 1,
        0x8003,
        0xfffe,
        2,
    ] {
        line.extend(word.to_be_bytes());
    }
    let mut page = Vec::new();
    for word in [0_u32, 0x10, 0] {
        page.extend(word.to_be_bytes());
    }
    let extent = if inline { height } else { font_size };
    let mut fields = [0_u16; 42];
    fields[2] = 1;
    fields[7] = 39;
    for i in [10, 13, 17, 18] {
        fields[i] = extent;
    }
    fields[14] = 222;
    fields[19] = font_size;
    fields[20] = 255;
    fields[21] = pitch;
    for field in fields {
        page.extend(field.to_be_bytes());
    }
    let mut view = vec![0; 10];
    let mut margins = vec![0, 0xd8];
    margins.extend(top.to_be_bytes());
    for _ in 0..3 {
        margins.extend(3000_u16.to_be_bytes());
    }
    margins.extend([0; 22]);
    let mut font = vec![0; 20];
    font[0] = 0x1f;
    font[3..5].copy_from_slice(&font_size.to_be_bytes());
    for (code, value) in [
        (0x1002_u16, margins.as_slice()),
        (0x1006, font.as_slice()),
        (0x1007, &[0]),
        (0x1008, &[0]),
    ] {
        view.extend(code.to_be_bytes());
        view.extend((value.len() as u16).to_be_bytes());
        view.extend(value);
    }
    parse_document(&cfb_with_streams(&[
        ("/DocumentText", &text),
        ("/Frame", &frame),
        ("/LineMark", &line),
        ("/PageMark", &page),
        (DOCUMENT_VIEW_STYLES_PATH, &view),
        ("/EmbedItems/Embedding 1/Contents", &contents),
    ]))
    .unwrap()
}

#[test]
fn image_mode_requires_matching_frame_control_and_complete_single_payload() {
    for mode in [
        NativeImageMode::Inline,
        NativeImageMode::Wrap,
        NativeImageMode::Front,
    ] {
        let document = image_document(mode, false, false);
        let bindings = document.image_frame_candidates();
        assert_eq!(bindings.len(), 1);
        assert_eq!(bindings[0].mode(), mode);
        assert_eq!(bindings[0].geometry_mm100(), [1200, 0, 3000, 1500]);
        assert!(
            image_document(mode, true, false)
                .image_frame_candidates()
                .is_empty()
        );
        assert!(
            image_document(mode, false, true)
                .image_frame_candidates()
                .is_empty()
        );
        let mut duplicate = document.clone();
        duplicate.push_object_frame_record(document.object_frame_records()[0].clone());
        assert!(duplicate.image_frame_candidates().is_empty());
        let mut fractional = document.clone();
        fractional.object_frame_records[0].raw_bytes[31] = 1;
        assert!(fractional.image_frame_candidates().is_empty());
    }
}

#[test]
fn native_image_and_text_share_bbox_order_source_ranges_and_measurement_targets() {
    for mode in [
        NativeImageMode::Inline,
        NativeImageMode::Wrap,
        NativeImageMode::Front,
    ] {
        let document = image_document(mode, false, false);
        let original = document.clone();
        let core = DocumentCore::from_document(document);
        let svg = core.render_page_svg(0).unwrap();
        assert!(svg.contains("rjtd-native-image\""));
        assert!(!svg.contains("rjtd-image-payload-diagnostic"));
        let image_at = svg.find("rjtd-native-image\"").unwrap();
        let text_at = svg.find("rjtd-native-image-text").unwrap();
        assert_eq!(image_at > text_at, mode == NativeImageMode::Front);
        let layer = core.get_page_layer_tree(0).unwrap();
        assert_json_brackets_balanced(&layer);
        assert!(layer.contains("\"modeCandidate\""));
        assert!(!layer.contains("imagePayloadDiagnostic"));
        let targets = core.page_text_advance_targets(0).unwrap();
        assert_eq!(targets.len(), 10);
        assert!(targets.windows(2).all(|p| p[0] < p[1]));
        let measured = targets.iter().map(|u| (*u, 8.0_f32)).collect();
        let resolved = core.render_page_svg_with_text_widths(0, &measured).unwrap();
        assert!(resolved.contains("rjtd-native-image\""));
        assert_eq!(core.document(), &original);
    }
}

#[test]
fn image_projection_rejects_edited_text_and_keeps_vertical_fallback() {
    let document = image_document(NativeImageMode::Wrap, false, false);
    let mut core = DocumentCore::from_document(document);
    let lines = core.page_text_lines(0).unwrap();
    assert!(
        native_image_projection(
            core.document(),
            core.page_layout,
            1,
            WritingMode::VerticalRl,
            lines,
            &BTreeMap::new()
        )
        .is_none()
    );
    let mut edited = core.document().clone();
    if let Block::Paragraph(p) = &mut edited.blocks[0]
        && let Inline::Text(t) = &mut p.inlines[0]
    {
        t.text.push('X');
    }
    core = DocumentCore::from_document(edited);
    assert!(
        !core
            .render_page_svg(0)
            .unwrap()
            .contains("rjtd-native-image\"")
    );
}

#[test]
fn image_text_baseline_follows_saved_row_extent_in_svg_and_layers() {
    use NativeImageMode::{Front, Inline, Wrap};
    for (mode, height, font, pitch, row) in [
        (Inline, 200, 370, 592, 370),
        (Inline, 1500, 370, 592, 1500),
        (Inline, 1000, 370, 592, 1000),
        (Inline, 1500, 494, 592, 1500),
        (Inline, 1500, 370, 1000, 1500),
        (Wrap, 1500, 370, 592, 370),
        (Front, 1500, 494, 592, 494),
    ] {
        let doc = image_document_with_metrics(mode, false, false, height, font, pitch, 3000);
        let core = DocumentCore::from_document(doc);
        let y = core.page_layout().margin_top_px() + hundredth_millimeters_to_css_px(row) * 0.875;
        let svg = core.render_page_svg(0).unwrap();
        let layer = core.get_page_layer_tree(0).unwrap();
        assert_eq!(svg.matches(&format!(" y=\"{y:.1}\"")).count(), 10);
        assert_eq!(layer.matches(&format!("\"baseline\":{y:.3}")).count(), 10);
    }
}

#[test]
fn image_text_box_stays_on_page_with_zero_top_margin() {
    let doc = image_document_with_metrics(NativeImageMode::Inline, false, false, 200, 370, 592, 0);
    let core = DocumentCore::from_document(doc);
    assert_eq!(core.page_layout().margin_top_px(), 0.0);
    let layer = core.get_page_layer_tree(0).unwrap();
    let runs: Vec<_> = layer.split("\"type\":\"textRun\"").skip(1).collect();
    assert_eq!(runs.len(), 10);
    assert!(
        runs.iter()
            .all(|run| run.split_once('}').unwrap().0.contains("\"y\":0.000,"))
    );
}

#[test]
fn wrapped_image_moves_only_glyphs_that_no_longer_fit_left_of_clearance() {
    let core = DocumentCore::from_document(image_document(NativeImageMode::Wrap, false, false));
    let targets = core.page_text_advance_targets(0).unwrap();
    let left = core.page_layout().margin_left_px();
    let right = left + hundredth_millimeters_to_css_px(1200 + 3000 + 200);
    // With 10 mm available, four advances of 2.49 mm fit, but four of 2.51 do not.
    for (advance, first_right) in [(249, 4), (251, 3)] {
        let width = hundredth_millimeters_to_css_px(advance);
        let measured = targets.iter().map(|u| (*u, width)).collect();
        let svg = core.render_page_svg_with_text_widths(0, &measured).unwrap();
        let runs: Vec<_> = svg
            .split("class=\"rjtd-native-image-text\"")
            .skip(1)
            .collect();
        assert_eq!(runs.len(), targets.len());
        assert!(runs[first_right].starts_with(&format!(" x=\"{right:.1}\"")));
    }
}

#[test]
fn resizes_the_png_payload_but_preserves_its_frame_and_rejects_stale_data() {
    let png = |width, height| {
        let mut bytes = std::io::Cursor::new(Vec::new());
        let img = image::RgbImage::from_fn(width, height, |_, _| image::Rgb([100, 255, 42]));
        img.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    };
    for mode in [
        NativeImageMode::Inline,
        NativeImageMode::Wrap,
        NativeImageMode::Front,
    ] {
        let doc = image_document(mode, false, false);
        let binding = &doc.image_frame_candidates()[0];
        let expected = doc.object_stream_candidates()[binding.image_index()].image_payload_spans()
            [binding.payload_index()]
        .payload();
        let replacement = png(2, 1);
        let limit = 1024 * 1024;
        let saved = doc
            .prepare_original_png_replacement(expected, &replacement, limit)
            .unwrap();
        let after = parse_document(&saved).unwrap();
        assert_eq!(after.image_frame_candidates(), doc.image_frame_candidates());
        assert!(
            after
                .prepare_original_png_replacement(expected, &replacement, limit)
                .is_err()
        );
        assert!(
            doc.prepare_original_png_replacement(expected, &png(1, 2), limit)
                .is_err()
        );
        assert!(
            doc.prepare_original_png_replacement(expected, &replacement[..32], limit)
                .is_err()
        );
    }
}

#[test]
#[ignore = "requires controlled RJTD_SAVE_FIXTURES"]
fn preserves_the_native_image_during_png_and_adjacent_unicode_edits() {
    let root = std::path::PathBuf::from(std::env::var_os("RJTD_SAVE_FIXTURES").unwrap());
    let expected = std::fs::read(root.join("red-blue-160x80.png")).unwrap();
    let mut bytes = std::io::Cursor::new(Vec::new());
    let img = image::RgbImage::from_fn(160, 80, |x, y| {
        image::Rgb([x as u8, y as u8, (x + y) as u8])
    });
    img.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    let replacement = bytes.into_inner();
    assert_ne!(replacement.len(), expected.len());
    let limit = 1024 * 1024;
    for name in [
        "image-inline",
        "image-floating-wrap",
        "image-floating-front",
    ] {
        let raw = std::fs::read(root.join(format!("{name}.jtd"))).unwrap();
        let doc = parse_document(&raw).unwrap();
        let saved = doc
            .prepare_original_png_replacement(&expected, &replacement, limit)
            .unwrap();
        let after = parse_document(&saved).unwrap();
        assert_eq!(doc.image_frame_candidates(), after.image_frame_candidates());
        let start = after
            .document_text_flow()
            .unwrap()
            .events()
            .iter()
            .find(|e| e.kind() == DocumentTextFlowKind::Text)
            .unwrap()
            .unit_start();
        let overflowing = after.prepare_original_text_edits(
            &[DocumentTextEdit {
                unit_start: start,
                expected: "",
                replacement: &"長".repeat(257),
            }],
            limit,
        );
        assert!(matches!(
            overflowing,
            Err(rjtd_core::Error::Unsupported(
                "text edit loses the original image frame association"
            ))
        ));
        let text = after
            .prepare_original_text_edits(
                &[DocumentTextEdit {
                    unit_start: start,
                    expected: "",
                    replacement: "文😀",
                }],
                limit,
            )
            .unwrap();
        let core = DocumentCore::from_bytes(&text).unwrap();
        assert_eq!(core.document().image_frame_candidates().len(), 1);
        let svg = core.render_page_svg(0).unwrap();
        assert!(
            svg.contains("data:image/png") && svg.contains("文") && svg.contains("😀"),
            "{name}"
        );
        let targets = core.page_text_advance_targets(0).unwrap();
        assert!(
            targets.contains(&(start + 1))
                && !targets.contains(&(start + 2))
                && targets.contains(&(start + 3))
        );
    }
}
