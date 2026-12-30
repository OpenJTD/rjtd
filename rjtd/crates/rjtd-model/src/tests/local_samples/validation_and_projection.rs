use super::*;
use crate::*;
use std::fs;

#[test]
fn recorded_header_panels_follow_both_styled_slots_when_available() {
    use rjtd_core::header_stream::panel_header_text_candidates;
    for name in [
        "ichitaro-20041103142937-seminar2004-part2_1-img-shortcutkey1.jtd",
        "ichitaro-20041103143104-seminar2004-part2_2-img-shortcutkey2.jtd",
        "ichitaro-20050214115206-seminar2004-part2_3-img-shortcutkey3.jtd",
        "ichitaro-20050214114830-seminar2004-part2_3-img-toolbox.jtd",
    ] {
        let path = local_samples_dir().join(name);
        if !path.exists() {
            continue;
        }
        let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        let slots =
            panel_header_text_candidates(raw_stream_bytes(&core.document, "/Header").unwrap())
                .unwrap();
        let svg = core.render_page_svg(0).unwrap();
        let layers = core.get_page_layer_tree(0).unwrap();
        assert_eq!(
            svg.matches("rjtd-recorded-header-panel").count(),
            2,
            "{name}"
        );
        assert_eq!(
            layers.matches(r#""type":"runningTextCandidate""#).count(),
            2,
            "{name}"
        );
        assert_eq!(
            layers
                .matches(r#""styleStream":"/TextLayoutStyle","styleNumber":5"#)
                .count(),
            2
        );
        for slot in slots {
            assert!(svg.contains(&format!(">{}</text>", escape_xml(slot.text()))));
            assert!(layers.contains(&format!(r#""text":{}"#, json_string(slot.text()))));
        }
        if name.ends_with("-toolbox.jtd") {
            assert!(core.recorded_picture_frame(0));
            assert!(!svg.contains("rjtd-page-frame-projection"));
            assert!(!layers.contains("pageFrameProjection"));
        }
    }
}

#[test]
fn recorded_grid_requires_a_complete_paint_plan_when_available() {
    for (name, visible, transparent) in [
        (
            "ichitaro-20030422194039-success-003-success_data-syokuhin.jtd",
            1316,
            0,
        ),
        (
            "ichitaro-20041103142937-seminar2004-part2_1-img-shortcutkey1.jtd",
            1041,
            0,
        ),
        (
            "ichitaro-20041103143104-seminar2004-part2_2-img-shortcutkey2.jtd",
            1251,
            0,
        ),
        (
            "ichitaro-20050214115206-seminar2004-part2_3-img-shortcutkey3.jtd",
            1571,
            26,
        ),
    ] {
        let path = local_samples_dir().join(name);
        if !path.exists() {
            continue;
        }
        let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        let svg = core.render_page_svg(0).unwrap();
        let layers = core.get_page_layer_tree(0).unwrap();
        let group = svg
            .split_once("class=\"rjtd-native-rule-borders\"")
            .unwrap()
            .1
            .split_once("</g>")
            .unwrap()
            .0;
        assert!(group.contains("data-reference-backed=\"true\""));
        assert_eq!(group.matches("<line ").count(), visible, "{name}");
        assert_eq!(
            layers
                .matches("\"projectionKind\":\"nativeRuleBorderProjection\"")
                .count(),
            visible + transparent,
            "{name}"
        );
        if name.ends_with("-syokuhin.jtd") {
            assert!(group.contains("stroke=\"#0000ff\""));
            assert!(group.contains("stroke-dasharray=\"1.28 1.28\""));
            assert!(layers.contains("\"strokeDasharray\":[1.28,1.28]"));
        }
    }
}

#[cfg(feature = "bitmap-images")]
#[test]
fn recorded_pictures_follow_source_pages_when_available() {
    for (name, expected) in [
        (
            "ichitaro-20050214114830-seminar2004-part2_3-img-toolbox.jtd",
            &[11][..],
        ),
        (
            "ichitaro-20030316045013-success-002-success_data-resume.jtd",
            &[0, 1, 0],
        ),
        (
            "ichitaro-20030422200204-success-002-success_data-kafun.jtd",
            &[2],
        ),
        (
            "ichitaro-20030326021145-success-002-success_data-tounyou.jtd",
            &[7],
        ),
        (
            "ichitaro-20030422210439-success-002-success_data-natsu.jtd",
            &[9, 0],
        ),
        (
            "ichitaro-20030415170937-success-001-success_data-fujimoto_file.jtd",
            &[3, 0, 0],
        ),
        (
            "ichitaro-20030316043238-success-001-success_data-iwata_file.jtd",
            &[0, 0, 1, 0, 1, 2, 0, 0, 0, 0, 1, 0, 0],
        ),
    ] {
        let path = local_samples_dir().join(name);
        if !path.exists() {
            continue;
        }
        let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        assert_eq!(core.page_count() as usize, expected.len());
        for (index, &count) in expected.iter().enumerate() {
            let page = index as u32;
            let svg = core.render_page_svg(page).unwrap();
            let ops = core.get_page_layer_tree(page).unwrap();
            assert_eq!(
                svg.matches("class=\"rjtd-recorded-picture\"").count(),
                count,
                "{name}, {page}"
            );
            assert_eq!(
                ops.matches("DocumentText+Frame+EmbeddingInfo+").count(),
                count,
                "{name}, {page}"
            );
            if name.ends_with("-natsu.jtd") {
                assert_eq!(
                    svg.matches("rjtd-recorded-metafile").count(),
                    if page == 0 { 680 } else { 0 }
                );
                assert_eq!(
                    ops.matches("recordedMetafile").count(),
                    if page == 0 { 680 } else { 0 }
                );
                if page == 0 {
                    for (id, count) in [(1, 29), (2, 515), (3, 136)] {
                        let key = format!(r#"class="rjtd-recorded-metafile" data-frame-id="{id}""#);
                        assert_eq!(svg.matches(&key).count(), count);
                    }
                    assert!(
                        svg.find("rjtd-recorded-metafile").unwrap()
                            < svg.find("rjtd-recorded-art").unwrap()
                    );
                    assert_eq!(
                        svg.matches(r#"class="rjtd-recorded-outline" data-frame-id="28""#)
                            .count(),
                        102
                    );
                    assert!(ops.contains(r#""fillRule":"evenodd","strokeColor":null"#));
                }
            }
            if name.ends_with("-fujimoto_file.jtd") && page == 0 {
                assert!(svg.contains(r#"class="rjtd-recorded-frame" data-frame-id="6""#));
                let frame = svg
                    .split_once(r#"class="rjtd-recorded-frame" data-frame-id="2""#)
                    .unwrap()
                    .1
                    .split_once('>')
                    .unwrap()
                    .0;
                assert!(frame.contains("rx=") && frame.contains(r##"fill="#ff0000""##));
                let label = svg
                    .split_once(">参加者募集中</text>")
                    .unwrap()
                    .0
                    .rsplit_once("<text ")
                    .unwrap()
                    .1;
                assert!(label.contains(r##"fill="#ffffff""##));
            }
            if name.ends_with("-iwata_file.jtd") && page == 10 {
                assert!(ops.contains(r#""source":"DocumentText+Frame+EmbeddingInfo+EmbeddedPress+DIB","frameId":8,"embeddingIndex":12"#));
                assert!(svg.contains("data:image/png;base64,"));
            }
            // Compare the top of each bounded raster with the local PDF,
            // not the order of the embedding streams or unrelated vector art.
            if page == 0 {
                let tops: &[(u16, u32)] = if name.ends_with("-fujimoto_file.jtd") {
                    &[(1, 8996), (3, 8374), (8, 21112)]
                } else if name.ends_with("-natsu.jtd") {
                    &[
                        (5, 10715),
                        (6, 13246),
                        (7, 13576),
                        (13, 7726),
                        (14, 12793),
                        (19, 12725),
                        (23, 24994),
                        (25, 18677),
                        (27, 24384),
                    ]
                } else {
                    &[]
                };
                for &(frame, top) in tops {
                    let key =
                        format!(r#"<image class="rjtd-recorded-picture" data-frame-id="{frame}""#);
                    let tag = svg.split_once(&key).unwrap().1.split_once('>').unwrap().0;
                    let actual = tag
                        .split_once(" y=\"")
                        .unwrap()
                        .1
                        .split_once('"')
                        .unwrap()
                        .0
                        .parse::<f32>()
                        .unwrap();
                    assert!((actual - hundredth_millimeters_to_css_px(top)).abs() < 0.5);
                }
            }
            if name.ends_with("-toolbox.jtd") {
                assert_eq!(ops.matches("data:image/gif;base64,").count(), count);
            }
        }
    }
}

#[test]
fn recorded_styled_frames_keep_their_paint_and_picture_clearance_when_available() {
    let path =
        local_samples_dir().join("ichitaro-20030422210439-success-002-success_data-natsu.jtd");
    if !path.exists() {
        return;
    }
    let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
    let page = core.page_box_text(core.page_layout(), 1).unwrap();
    assert_eq!(page.decorations.len(), 8);
    let svg = core.render_page_svg(0).unwrap();
    let layers = core.get_page_layer_tree(0).unwrap();
    assert_eq!(svg.matches(r#"class="rjtd-recorded-frame""#).count(), 8);
    assert_eq!(svg.matches(r#"stroke-dasharray="1.512 1.512""#).count(), 2);
    assert_eq!(
        layers.matches(r#""strokeDashArray":[1.512,1.512]"#).count(),
        2
    );
    assert_eq!(
        layers
            .matches(r#""projectionKind":"recordedFrameDecoration""#)
            .count(),
        8
    );
    for (id, color, outline) in [
        (4, "#ff9933", false),
        (20, "#008000", false),
        (21, "#008000", true),
        (22, "#008000", true),
        (24, "#800000", true),
        (26, "#800000", true),
    ] {
        let shape = page.decorations.iter().find(|d| d.id == id).unwrap();
        assert_eq!(shape.color, color);
        assert_eq!(shape.stroke.is_some(), outline);
    }
    // Compare the source byte boundaries at a change of picture opening.
    // No text is inserted to supply the gaps around Latin letters.
    let at = |start| {
        page.slots
            .iter()
            .find(|slot| slot.source_span.byte_start() == start)
            .unwrap()
    };
    for (before, after) in [(6334, 6366), (6390, 6394), (8202, 8204)] {
        assert_eq!(at(before).source_span.byte_end(), after);
        assert!(at(after).baseline() > at(before).baseline());
        assert!(at(before).spacing.is_some());
        assert_eq!(at(before).frame_ink().1, at(before).font_size);
    }
    assert!((at(8176).baseline() - at(8202).baseline()).abs() < 0.01);
    assert!(at(6332).x > at(6322).x + at(6322).font_size * 5.5);
    let mut checked = 0;
    let mut headings = 0;
    for slot in &page.slots {
        let f = slot.frame_source.as_ref().unwrap();
        if f.frame_id != 4 {
            continue;
        }
        let (color, advance) = slot.frame_ink();
        let mut x = slot.x;
        let y = slot.y + slot.font_size;
        if color == "#990066" {
            headings += 1;
        }
        // The left cell adjoins an inset picture from 107.15 to 125.82 mm.
        if (hundredth_millimeters_to_css_px(10715)..hundredth_millimeters_to_css_px(12582))
            .contains(&y)
        {
            for c in slot.text.chars() {
                if !c.is_whitespace() {
                    assert!(x >= hundredth_millimeters_to_css_px(5999));
                    checked += 1;
                }
                x += advance * display_column_width(c) as f32 * 0.5;
            }
        }
    }
    assert!(checked > 50);
    assert_eq!(headings, 2);
}

#[test]
fn recorded_art_uses_verified_frame_coordinates_on_the_original_page_when_available() {
    for (name, page, expected) in [
        (
            "ichitaro-20030422210439-success-002-success_data-natsu.jtd",
            0,
            &[(0, 14)][..],
        ),
        (
            "ichitaro-20030315133825-success-001-success_data-kazoku_ryoko.jtd",
            0,
            &[(0, 14), (2, 7)],
        ),
        (
            "ichitaro-20030326021145-success-002-success_data-tounyou.jtd",
            0,
            &[(0, 8), (1, 24)],
        ),
        (
            "ichitaro-20030422200204-success-002-success_data-kafun.jtd",
            0,
            &[(0, 8), (1, 34)],
        ),
        (
            "ichitaro-20030415170937-success-001-success_data-fujimoto_file.jtd",
            0,
            &[(0, 537), (4, 447), (5, 281)],
        ),
        (
            "ichitaro-20030316043238-success-001-success_data-iwata_file.jtd",
            10,
            &[(0, 27), (9, 8)],
        ),
    ] {
        let path = local_samples_dir().join(name);
        if !path.exists() {
            continue;
        }
        let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        let svg = core.render_page_svg(page).unwrap();
        let ops = core.get_page_layer_tree(page).unwrap();
        assert!(!svg.contains("rjtd-title-rounded-frame"), "{name}");
        assert!(!ops.contains("titleRoundedFrame"));
        let total: usize = expected.iter().map(|(_, n)| n).sum();
        assert_eq!(
            ops.matches(r#""projectionKind":"recordedArtwork""#).count(),
            total,
            "{name}"
        );
        for &(frame, n) in expected {
            let prefix = format!(r#"class="rjtd-recorded-art" data-frame-id="{frame}""#);
            assert_eq!(svg.matches(&prefix).count(), n, "{name}, frame {frame}");
        }
        if page == 10 {
            assert!(
                !core
                    .render_page_svg(0)
                    .unwrap()
                    .contains("rjtd-recorded-art")
            );
            assert!(ops.contains("foreground-only"));
        }
        if name.ends_with("-kazoku_ryoko.jtd") {
            assert!(ops.contains("palette-even-spacing"));
            assert!(ops.contains(r#""sourceStream":"/EmbedFrame""#));
        }
    }
}

#[test]
fn recorded_figure_lines_follow_their_own_frame_storages_when_available() {
    for (name, ids) in [
        (
            "ichitaro-20030422210439-success-002-success_data-natsu.jtd",
            &[8, 9, 10, 11, 12, 15, 16, 17, 18][..],
        ),
        (
            "ichitaro-20030315133825-success-001-success_data-kazoku_ryoko.jtd",
            &[5, 8],
        ),
    ] {
        let file = local_samples_dir().join(name);
        if !file.exists() {
            continue;
        }
        let core = DocumentCore::from_bytes(&fs::read(file).unwrap()).unwrap();
        let svg = core.render_page_svg(0).unwrap();
        let layer = core.get_page_layer_tree(0).unwrap();
        assert_eq!(svg.matches("rjtd-recorded-connector").count(), ids.len());
        assert_eq!(layer.matches("recordedFrameConnector").count(), ids.len());
        for id in ids {
            assert!(svg.contains(&format!(
                r#"class="rjtd-recorded-connector" data-frame-id="{id}""#
            )));
        }
        if name.ends_with("-kazoku_ryoko.jtd") {
            // The three nested outlines and the twelve main illustrations
            // address different FigureData storages.
            let paths = [
                (1, 1),
                (6, 1),
                (7, 1),
                (9, 6),
                (10, 6),
                (11, 8),
                (12, 5),
                (13, 4),
                (14, 7),
                (15, 18),
                (16, 11),
                (17, 21),
                (18, 21),
                (19, 21),
                (20, 37),
            ];
            let total = paths.iter().map(|&(_, n)| n).sum::<usize>();
            assert_eq!(svg.matches("rjtd-recorded-outline").count(), total);
            assert_eq!(layer.matches("recordedFrameOutline").count(), total);
            for (frame, count) in paths {
                let key = format!(r#"class="rjtd-recorded-outline" data-frame-id="{frame}""#);
                assert_eq!(svg.matches(&key).count(), count, "frame {frame}");
            }
            assert_eq!(svg.matches("rjtd-recorded-shading").count(), 6);
            assert_eq!(layer.matches("recordedRunShading").count(), 6);
            assert_eq!(layer.matches(r#""pattern":"staggered-dots""#).count(), 4);
            assert!(svg.contains(r##"fill="#9966ff""##));
            assert!(svg.contains("<radialGradient "));
            for id in [6, 7] {
                let key = format!(r#"class="rjtd-recorded-outline" data-frame-id="{id}""#);
                let tag = svg.split_once(&key).unwrap().1.split_once('>').unwrap().0;
                assert!(tag.contains(r##"fill="#ff0000""##));
            }
            let ringed = svg
                .split_once(r#"class="rjtd-recorded-outline" data-frame-id="1""#)
                .unwrap()
                .1
                .split_once('>')
                .unwrap()
                .0;
            assert_eq!(ringed.matches("L ").count(), 163);
            assert_eq!(ringed.matches(" A ").count(), 4);
            // The small run on the third physical row must not displace
            // the later lines by adding a break before trailing blanks.
            for (id, top) in [(5, 11286), (8, 10554)] {
                let prefix = format!(r#"class="rjtd-recorded-connector" data-frame-id="{id}""#);
                let tag = svg
                    .split_once(&prefix)
                    .unwrap()
                    .1
                    .split_once('>')
                    .unwrap()
                    .0;
                let y = tag
                    .split_once(" y1=\"")
                    .unwrap()
                    .1
                    .split_once('"')
                    .unwrap()
                    .0
                    .parse::<f32>()
                    .unwrap();
                assert!((y - hundredth_millimeters_to_css_px(top)).abs() < 0.2);
            }
            assert!(layer.contains(r##""fillColor":"#e1e1e1""##));
            assert!(layer.contains(r##""strokeColor":"#33ffcc""##));
        } else {
            assert!(
                !core
                    .render_page_svg(1)
                    .unwrap()
                    .contains("rjtd-recorded-connector")
            );
        }
    }
}

#[test]
fn recorded_text_frames_follow_body_pages_when_available() {
    for (name, expected) in [
        (
            "ichitaro-20030422210439-success-002-success_data-natsu.jtd",
            &[945, 0][..],
        ),
        (
            "ichitaro-20030415170937-success-001-success_data-fujimoto_file.jtd",
            &[14, 64, 0],
        ),
        (
            "ichitaro-20030316043238-success-001-success_data-iwata_file.jtd",
            &[0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ),
        (
            "ichitaro-20030315133825-success-001-success_data-kazoku_ryoko.jtd",
            &[153],
        ),
        (
            "ichitaro-20030326021145-success-002-success_data-tounyou.jtd",
            &[99],
        ),
        (
            "ichitaro-20030422200204-success-002-success_data-kafun.jtd",
            &[258],
        ),
    ] {
        let path = local_samples_dir().join(name);
        if !path.exists() {
            continue;
        }
        let mut core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        assert!(core.has_recorded_boxes(), "{name}");
        assert_eq!(core.page_count() as usize, expected.len());
        let bytes = raw_stream_bytes(core.document(), LAYOUT_BOX_TEXT_PATH).unwrap();
        for (page, &count) in expected.iter().enumerate() {
            let projection = core.page_box_text(core.page_layout(), page + 1);
            let slots = projection.as_ref().map_or(&[][..], |p| p.slots.as_slice());
            assert_eq!(
                slots
                    .iter()
                    .flat_map(|s| s.text.chars())
                    .filter(|c| !c.is_whitespace())
                    .count(),
                count,
                "{name} page {}",
                page + 1
            );
            for slot in slots {
                let span = &slot.source_span;
                let raw = &bytes[span.byte_start()..span.byte_end()];
                assert!(
                    raw.as_chunks::<2>()
                        .0
                        .iter()
                        .map(|u| u16::from_be_bytes(*u))
                        .eq(slot.text.encode_utf16())
                );
                assert!(slot.frame_source.is_some());
                assert!(slot.y >= 0.0 && slot.y + slot.font_size <= core.page_layout().height_px());
            }
        }
        if name.ends_with("-natsu.jtd") {
            let snapshot = core.save_snapshot();
            let layout = core.page_layout();
            core.insert_text(0, 0, 0, "A").unwrap();
            assert!(!core.has_recorded_boxes());
            core.restore_snapshot(snapshot).unwrap();
            assert_eq!(core.page_layout(), layout);
            assert!(core.has_recorded_boxes());
            assert!(core.page_box_text(layout, 2).is_none());
        }
    }
}

#[test]
fn indexed_body_keeps_physical_runs_and_page_limits_when_available() {
    let path =
        local_samples_dir().join("ichitaro-20030316043238-success-001-success_data-iwata_file.jtd");
    if !path.exists() {
        return;
    }
    let mut core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
    assert_eq!(core.page_count(), 13);
    let visible = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let body = visible(&core.plain_text());
    assert_eq!(body.chars().count(), 9871);
    assert!(
        core.pages
            .iter()
            .flatten()
            .all(|l| l.recorded_slot.is_some())
    );
    let rendered = core
        .pages
        .iter()
        .flatten()
        .map(PageTextLine::text)
        .collect::<String>();
    for (page, count) in [
        163, 161, 157, 161, 161, 161, 161, 161, 161, 161, 161, 164, 162,
    ]
    .into_iter()
    .enumerate()
    {
        let lines = core.recorded_rule_borders(page + 1).unwrap();
        assert_eq!(lines.len(), count);
        assert!(lines.iter().all(|s| s.visible && s.reference_backed));
        let bottom = lines
            .iter()
            .filter(|s| s.direction == "right")
            .map(|s| s.points[1])
            .reduce(f32::max)
            .unwrap();
        let last = match page {
            0 => 21458,
            2 => 21399,
            _ => 21528,
        };
        assert_eq!(bottom, hundredth_millimeters_to_css_px(2312 + last));
        let dashed = lines.iter().filter(|s| s.dashed).count();
        assert_eq!(
            dashed,
            match page {
                11 => 3,
                12 => 1,
                _ => 0,
            }
        );
    }
    // Outer bounds of the two enlarged initials and the two left-hand
    // pictures. Their rows must not start underneath the frame.
    for (page, x, baseline) in [
        (2, 6949, 3574),
        (4, 6950, 4126),
        (5, 8026, 7990),
        (11, 5398, 14062),
    ] {
        assert!(
            core.pages[page - 1].iter().any(|line| {
                let slot = line.recorded_slot.unwrap();
                let position = slot.placement();
                let origin = f64::from(hundredth_millimeters_to_css_px(x));
                let y = f64::from(hundredth_millimeters_to_css_px(baseline));
                (position.x - origin).abs() < 0.01
                    && (position.y + f64::from(slot.font_size(line.text()).px) - y).abs() < 0.01
            }),
            "page {page}"
        );
    }
    let (index, heading) = core.pages[0]
        .iter()
        .enumerate()
        .find(|(_, line)| {
            let slot = line.recorded_slot.unwrap();
            slot.has_grid_advance()
                && slot.font_size(line.text()).px == hundredth_millimeters_to_css_px(846)
        })
        .unwrap();
    let slot = heading.recorded_slot.unwrap();
    let height = slot.font_size(heading.text()).px;
    assert_eq!(
        slot.advance_px(height),
        hundredth_millimeters_to_css_px(438)
    );
    for offset in heading.char_start()..=heading.char_end() {
        let cursor = cursor_rect_from_line(core.page_layout, 0, index, heading, offset);
        assert_eq!(
            char_offset_for_x(core.page_layout, heading, cursor.x),
            offset
        );
    }
    // Local glyph bounds in the PDF measurement pass can change the
    // glyph transform, but never the x origins of subsequent fragments.
    let targets = core.page_text_advance_targets(9).unwrap();
    let widths = targets.into_iter().map(|unit| (unit, 42.0)).collect();
    let first = core.render_page_svg(9).unwrap();
    let measured = core.render_page_svg_with_text_widths(9, &widths).unwrap();
    let origins = |svg: &str| {
        svg.split(r#"<text class="rjtd-text" x=""#)
            .skip(1)
            .map(|s| s.split_once('"').unwrap().0.to_owned())
            .collect::<Vec<_>>()
    };
    assert!(!origins(&first).is_empty());
    assert!(first.contains("data-grid-scale-candidate"));
    assert_ne!(first, measured);
    assert_eq!(origins(&first), origins(&measured));
    assert_eq!(visible(&rendered), body);
    assert!(matches!(
        DocumentCore::from_document_with_limits(
            core.document().clone(),
            ParseLimits::DEFAULT.with_max_pages(12)
        ),
        Err(Error::ResourceLimit {
            resource: "document pages",
            ..
        })
    ));
    core.insert_text(0, 0, 0, "A").unwrap();
    assert!(core.recorded_rule_borders(1).is_none());
    assert!(
        core.pages
            .iter()
            .flatten()
            .all(|l| l.recorded_slot.is_none())
    );
}

#[test]
#[ignore = "requires the local source-y baseline sweep"]
fn links_each_rendered_cell_to_its_source_without_a_second_text_run() {
    let path =
        local_samples_dir().join("ichitaro-source-y-probe/corpus/baseline-sweep/060_table_3x3.jtd");
    let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
    let layer = core.get_page_layer_tree(0).unwrap();
    let svg = core.render_page_svg(0).unwrap();
    let (ops, sources) = layer.split_once(r#""textSources":["#).unwrap();
    assert_eq!(ops.matches(r#""type":"textRun""#).count(), 1);
    assert!(ops.contains(r#""text":"P01""#));
    assert_eq!(ops.matches(r#""sourceIds":"#).count(), 9);
    let replay = core.get_canvaskit_replay_plan(0, "default").unwrap();
    assert_eq!(replay.matches(r#""opType":"textRun""#).count(), 1);
    assert!(replay.contains(r#""path":"root/leaf/1","opType":"textRun""#));
    assert!(replay.contains(r#""detail":"projectionKind=fallback;sourceId=0""#));
    for index in 0..9 {
        let id = index + 1;
        let label = format!("R{:02}C{:02}", index / 3 + 1, index % 3 + 1);
        let marker = format!(r#""renderText":"{label}""#);
        let (_, rest) = ops.split_once(&marker).unwrap();
        let cell = rest.split_once(r#""sourceIds":"#).unwrap().1;
        assert!(cell.starts_with(&format!("[{id}]")));
        assert!(sources.contains(&format!(r#""id":{id},"text":"{label}""#)));
        assert_eq!(svg.matches(&format!(">{label}</text>")).count(), 1);
    }
}

#[test]
fn local_samples_produce_validation_warning_json_when_available() {
    let sample_dir = local_samples_dir();
    if !sample_dir.exists() {
        return;
    }

    let mut sample_count = 0usize;
    let mut warning_sample_count = 0usize;
    let mut control_boundary_count = 0usize;
    let mut control_range_overlap_count = 0usize;
    let mut text_boundary_candidate_count = 0usize;
    let mut projected_control_count = 0usize;
    let mut page_control_layout_count = 0usize;
    let mut failures = Vec::new();

    let no_jtd_samples = fs::read_dir(&sample_dir).unwrap().all(|entry| {
        !entry
            .unwrap()
            .path()
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|ext| matches!(ext, "jtd" | "jtt" | "jttc"))
    });
    if no_jtd_samples {
        return;
    }

    for entry in fs::read_dir(&sample_dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
            continue;
        };
        if !matches!(extension, "jtd" | "jtt" | "jttc") {
            continue;
        }

        sample_count += 1;
        let bytes = fs::read(&path).unwrap();
        match DocumentCore::from_bytes(&bytes) {
            Ok(core) => {
                control_boundary_count += core.document().text_control_boundaries().len();
                control_range_overlap_count += core
                    .document()
                    .text_count_ranges()
                    .iter()
                    .map(|range| range.control_range_overlaps().len())
                    .sum::<usize>();
                text_boundary_candidate_count += core.document().text_boundary_candidates().len();
                if !core.document().text_boundary_candidates().is_empty() {
                    let info = core.get_document_info();
                    assert!(info.contains("\"textBoundaryCandidateCount\":"));
                    assert!(info.contains("\"textBoundaryCandidates\":["));
                    assert!(info.contains("\"kind\":\"controlDelimitedTextCountRange\""));
                }
                let projected_controls = projected_text_controls(core.document());
                projected_control_count += projected_controls.len();
                if !projected_controls.is_empty() {
                    for page in 0..core.page_count() {
                        let layout = core.get_page_control_layout(page).unwrap();
                        assert!(layout.starts_with("{\"controls\":["));
                        if layout.contains("\"type\":\"jtdControl\"") {
                            assert!(layout.contains("\"source\":\"textControlBoundary\""));
                            assert!(layout.contains("\"decoded\":false"));
                            page_control_layout_count += 1;
                            break;
                        }
                    }
                }
                let warnings = core.get_validation_warnings();
                assert!(warnings.starts_with("{\"count\":"));
                assert!(warnings.contains("\"summary\":{"));
                assert!(warnings.contains("\"warnings\":["));
                if !warnings.contains("\"count\":0") {
                    warning_sample_count += 1;
                }
            }
            Err(error) => failures.push(format!("{}: {error}", path.display())),
        }
    }

    assert_eq!(failures, Vec::<String>::new());
    if sample_count == 0 {
        return;
    }
    assert!(warning_sample_count > 0);
    assert!(control_boundary_count > 0);
    if control_range_overlap_count == 0 {
        return;
    }
    assert!(text_boundary_candidate_count > 0);
    assert_eq!(text_boundary_candidate_count, control_range_overlap_count);
    assert!(projected_control_count > 0);
    assert!(page_control_layout_count > 0);
}

#[test]
fn local_samples_project_column_grid_candidates_to_svg_and_layer_tree_when_available() {
    let sample_dir = local_samples_dir();
    if !sample_dir.exists() {
        return;
    }

    let mut _sample_count = 0usize;
    let mut files_with_grid = 0usize;
    let mut grid_candidate_count = 0usize;
    let mut svg_overlay_count = 0usize;
    let mut layer_op_count = 0usize;
    let mut source_derived_layout_count = 0usize;
    let mut source_derived_svg_overlay_count = 0usize;
    let mut failures = Vec::new();

    let no_jtd_samples = fs::read_dir(&sample_dir).unwrap().all(|entry| {
        !entry
            .unwrap()
            .path()
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|ext| matches!(ext, "jtd" | "jtt" | "jttc"))
    });
    if no_jtd_samples {
        return;
    }

    for entry in fs::read_dir(&sample_dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
            continue;
        };
        if !matches!(extension, "jtd" | "jtt" | "jttc") {
            continue;
        }
        if !path.with_extension("pdf").exists() {
            continue;
        }

        _sample_count += 1;
        let bytes = fs::read(&path).unwrap();
        match DocumentCore::from_bytes(&bytes) {
            Ok(core) => {
                let current_grid_count = core
                    .document()
                    .table_candidates()
                    .iter()
                    .filter(|candidate| candidate.column_segment_grid_candidate().is_some())
                    .count();
                if current_grid_count == 0 {
                    continue;
                }

                files_with_grid += 1;
                grid_candidate_count += current_grid_count;
                let svg = core.render_page_svg(0).unwrap();
                let layer_tree = core.get_page_layer_tree(0).unwrap();
                svg_overlay_count += svg.matches("class=\"rjtd-column-grid-candidate\"").count();
                source_derived_svg_overlay_count += svg
                    .matches("data-projection-kind=\"sourceDerivedDiagnosticProjection\"")
                    .count();
                layer_op_count += layer_tree
                    .matches("\"type\":\"tableGridCandidate\"")
                    .count();
                source_derived_layout_count += layer_tree
                    .matches(
                        "\"sourceDerivedLayoutCandidate\":{\"source\":\"documentTextLineHeaders+fallbackTextAnchors\"",
                    )
                    .count();

                if svg.contains("class=\"rjtd-column-grid-candidate\"") {
                    assert!(
                        svg.contains("data-projection-kind=\"tableProjection\"")
                            || svg.contains(
                                "data-projection-kind=\"sourceDerivedDiagnosticProjection\""
                            )
                    );
                    assert!(svg.contains("data-source-derived-layout-candidate=\""));
                    assert!(svg.contains("data-decoded=\"false\""));
                    assert!(svg.contains("data-geometry-decoded=\"false\""));
                    assert!(svg.contains("data-col-count-candidate=\""));
                }
                if svg.contains("data-projection-kind=\"sourceDerivedDiagnosticProjection\"") {
                    assert!(svg.contains("data-reference-backed=\"false\""));
                    assert!(svg.contains("data-placement-derived-from-source=\"true\""));
                }
                if local_sample_has_capability(
                    &path,
                    LocalSampleCapability::UsesReferenceBackedColumnGridProjection,
                ) {
                    assert!(
                        !svg.contains("data-projection-kind=\"sourceDerivedDiagnosticProjection\"")
                    );
                }
                assert!(
                    layer_tree.contains("\"projectionKind\":\"diagnosticProjection\"")
                        || layer_tree.contains("\"projectionKind\":\"tableProjection\"")
                );
                assert!(layer_tree.contains("\"decoded\":false"));
                assert!(layer_tree.contains("\"geometryDecoded\":false"));
            }
            Err(error) => failures.push(format!("{}: {error}", path.display())),
        }
    }

    assert_eq!(failures, Vec::<String>::new());
    if files_with_grid == 0 {
        return;
    }
    assert!(svg_overlay_count <= grid_candidate_count);
    assert_eq!(layer_op_count, grid_candidate_count);
    if source_derived_layout_count == 0 {
        return;
    }
    assert!(source_derived_svg_overlay_count <= source_derived_layout_count);
}

#[test]
#[cfg(feature = "bitmap-images")]
fn local_samples_project_image_payload_diagnostics_when_available() {
    let sample_dir = local_samples_dir();
    if !sample_dir.exists() {
        return;
    }

    let mut _sample_count = 0usize;
    let mut files_with_images = 0usize;
    let mut image_payload_count = 0usize;
    let mut projected_payload_count = 0usize;
    let mut svg_overlay_count = 0usize;
    let mut layer_op_count = 0usize;
    let mut overlay_json_count = 0usize;
    let mut ownership_proven_count = 0usize;
    let mut frame_geometry_candidate_count = 0usize;
    let mut embedding_frame_trace_count = 0usize;
    let mut source_frame_record_geometry_count = 0usize;
    let mut candidate_frame_bbox_count = 0usize;
    let mut payload_frame_aspect_fit_count = 0usize;
    let mut final_gate_blocker_count = 0usize;
    let mut failures = Vec::new();

    let no_jtd_samples = fs::read_dir(&sample_dir).unwrap().all(|entry| {
        !entry
            .unwrap()
            .path()
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|ext| matches!(ext, "jtd" | "jtt" | "jttc"))
    });
    if no_jtd_samples {
        return;
    }

    for entry in fs::read_dir(&sample_dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
            continue;
        };
        if !matches!(extension, "jtd" | "jtt" | "jttc") {
            continue;
        }

        _sample_count += 1;
        let bytes = fs::read(&path).unwrap();
        match DocumentCore::from_bytes(&bytes) {
            Ok(core) => {
                let current_payload_count = image_payload_diagnostics(&core).len();
                if current_payload_count == 0 {
                    continue;
                }

                files_with_images += 1;
                image_payload_count += current_payload_count;
                projected_payload_count +=
                    current_payload_count.min(APP_IMAGE_DIAGNOSTIC_MAX_OVERLAYS);
                let svg = core.render_page_svg(0).unwrap();
                let layer_tree = core.get_page_layer_tree(0).unwrap();
                let overlay_images = core.get_page_overlay_images(0).unwrap();
                svg_overlay_count += svg
                    .matches("class=\"rjtd-image-payload-diagnostic\"")
                    .count();
                layer_op_count += layer_tree
                    .matches("\"type\":\"imagePayloadDiagnostic\"")
                    .count();
                overlay_json_count += overlay_images
                    .matches("\"type\":\"jtdImagePayloadCandidate\"")
                    .count();
                ownership_proven_count += layer_tree.matches("\"ownershipProven\":true").count();
                frame_geometry_candidate_count += layer_tree
                    .matches("\"frameGeometryCandidatePresent\":true")
                    .count();
                embedding_frame_trace_count += layer_tree
                    .matches("\"embeddingFrameTracePresent\":true")
                    .count();
                source_frame_record_geometry_count += layer_tree
                    .matches("\"sourceFrameRecordGeometryPresent\":true")
                    .count();
                candidate_frame_bbox_count += layer_tree
                    .matches("\"candidateFrameBBox\":{\"source\":\"EmbeddingInfo+/FrameRecord\"")
                    .count();
                payload_frame_aspect_fit_count += layer_tree
                    .matches("\"payloadFrameAspectFit\":{\"source\":\"imagePayloadDimensions+/FrameRecord\"")
                    .count();
                final_gate_blocker_count += layer_tree
                    .matches(
                        "\"renderPromotionBlockedReason\":\"image-payload-frame-geometry-present-but-page-assignment-and-paint-order-unproven\"",
                    )
                    .count();

                assert!(svg.contains("data:image/png;base64,"));
                assert!(svg.contains("data-decoded=\"false\""));
                assert!(svg.contains("data-geometry-decoded=\"false\""));
                assert!(svg.contains("data-placement-proven=\"false\""));
                assert!(svg.contains("data-diagnostic-renderable=\"true\""));
                assert!(svg.contains("data-renderable=\"false\""));
                assert!(svg.contains("data-frame-reference-row-count=\""));
                assert!(svg.contains("data-frame-coordinate-row-count=\""));
                assert!(svg.contains("data-frame-linked-window-row-count=\""));
                assert!(svg.contains("data-frame-geometry-candidate-present=\""));
                assert!(svg.contains("data-embedding-frame-trace-present=\""));
                assert!(svg.contains("data-source-frame-record-geometry-present=\""));
                assert!(svg.contains("data-candidate-frame-bbox-present=\""));
                assert!(svg.contains("data-candidate-frame-x=\""));
                assert!(svg.contains("data-candidate-frame-y=\""));
                assert!(svg.contains("data-candidate-frame-width=\""));
                assert!(svg.contains("data-candidate-frame-height=\""));
                assert!(svg.contains("data-payload-frame-aspect-fit-present=\""));
                assert!(svg.contains("data-payload-frame-aspect-delta-permille=\""));
                assert!(svg.contains("data-best-payload-frame-aspect-delta-permille=\""));
                assert!(svg.contains("data-current-payload-best-frame-aspect-candidate=\""));
                assert!(layer_tree.contains("\"placementProven\":false"));
                assert!(layer_tree.contains("\"diagnosticRenderable\":true"));
                assert!(layer_tree.contains("\"renderable\":false"));
                assert!(layer_tree.contains("\"ownershipProven\":"));
                assert!(layer_tree.contains("\"frameReferenceRowCount\":"));
                assert!(layer_tree.contains("\"frameCoordinateRowCount\":"));
                assert!(layer_tree.contains("\"frameLinkedWindowRowCount\":"));
                assert!(layer_tree.contains("\"frameGeometryCandidatePresent\":"));
                assert!(layer_tree.contains("\"embeddingFrameTracePresent\":"));
                assert!(layer_tree.contains("\"sourceFrameRecordGeometryPresent\":"));
                assert!(layer_tree.contains("\"sourceFrameTrace\":"));
                assert!(layer_tree.contains("\"candidateFrameBBox\":"));
                assert!(layer_tree.contains("\"payloadFrameAspectFit\":"));
                assert!(layer_tree.contains("\"pageGeometryProven\":false"));
                assert!(layer_tree.contains("\"paintOrderDecoded\":false"));
                assert!(layer_tree.contains("\"renderPromotionBlockedReason\":"));
                assert!(layer_tree.contains("\"objectEnvelope\":"));
                assert!(overlay_images.contains("\"placementProven\":false"));
                assert!(overlay_images.contains("\"geometryDecoded\":false"));
                assert!(overlay_images.contains("\"diagnosticRenderable\":true"));
                assert!(overlay_images.contains("\"renderable\":false"));
                assert!(overlay_images.contains("\"ownershipProven\":"));
                assert!(overlay_images.contains("\"frameReferenceRowCount\":"));
                assert!(overlay_images.contains("\"frameCoordinateRowCount\":"));
                assert!(overlay_images.contains("\"frameLinkedWindowRowCount\":"));
                assert!(overlay_images.contains("\"frameGeometryCandidatePresent\":"));
                assert!(overlay_images.contains("\"embeddingFrameTracePresent\":"));
                assert!(overlay_images.contains("\"sourceFrameRecordGeometryPresent\":"));
                assert!(overlay_images.contains("\"sourceFrameTrace\":"));
                assert!(overlay_images.contains("\"candidateFrameBBox\":"));
                assert!(overlay_images.contains("\"payloadFrameAspectFit\":"));
                assert!(overlay_images.contains("\"pageGeometryProven\":false"));
                assert!(overlay_images.contains("\"paintOrderDecoded\":false"));
                assert!(overlay_images.contains("\"renderPromotionBlockedReason\":"));
                assert!(overlay_images.contains("\"objectEnvelope\":"));
            }
            Err(error) => failures.push(format!("{}: {error}", path.display())),
        }
    }

    assert_eq!(failures, Vec::<String>::new());
    if files_with_images == 0 {
        return;
    }
    assert_eq!(svg_overlay_count, projected_payload_count);
    assert_eq!(layer_op_count, projected_payload_count);
    assert_eq!(overlay_json_count, image_payload_count);
    assert!(ownership_proven_count > 0);
    assert!(frame_geometry_candidate_count > 0);
    assert!(embedding_frame_trace_count > 0);
    assert!(source_frame_record_geometry_count > 0);
    assert!(candidate_frame_bbox_count > 0);
    assert!(payload_frame_aspect_fit_count > 0);
    assert!(final_gate_blocker_count > 0);
}

#[test]
fn local_ruled_sheets_keep_all_text_on_their_original_page_when_available() {
    for (name, landscape) in [
        (
            "ichitaro-20030422194039-success-003-success_data-syokuhin.jtd",
            false,
        ),
        (
            "ichitaro-20041103142937-seminar2004-part2_1-img-shortcutkey1.jtd",
            true,
        ),
        (
            "ichitaro-20041103143104-seminar2004-part2_2-img-shortcutkey2.jtd",
            true,
        ),
        (
            "ichitaro-20050214115206-seminar2004-part2_3-img-shortcutkey3.jtd",
            true,
        ),
    ] {
        let path = local_samples_dir().join(name);
        if !path.exists() {
            continue;
        }
        let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        assert_eq!(core.page_count(), 1);
        assert_eq!(core.page_layout().landscape(), landscape);
        let lines = core.page_text_lines(0).unwrap();
        let body = core.plain_text();
        assert!(
            lines
                .iter()
                .flat_map(|line| line.text().chars())
                .eq(body.chars().filter(|c| *c != '\n'))
        );
        let svg = core.render_page_svg(0).unwrap();
        let mut checked = 0;
        for line in lines {
            let text = line.text();
            if !text.trim().is_empty() && body.matches(text).count() == 1 {
                let label = format!(">{}</text>", escape_xml(text));
                let count = svg.matches(&label).count();
                assert!(count <= 1);
                checked += count;
            }
        }
        assert!(checked > 0);
    }
}

#[test]
fn recorded_form_and_report_rows_keep_wrapped_lines_and_anchored_cells_when_available() {
    for (name, counts, borders) in [
        (
            "justsystems-20090203011020-jp-msg-data-kaijiseikyu.jtd",
            &[1026][..],
            475,
        ),
        (
            "justsystems-20141231075048-jp-msg-data-kaijiseikyu.jtd",
            &[1064][..],
            494,
        ),
        (
            "ichitaro-success-report-20030316045810.jtd",
            &[181, 914, 1256, 1200, 1118, 1069][..],
            0,
        ),
    ] {
        let path = local_samples_dir().join(name);
        if !path.exists() {
            continue;
        }
        let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        assert_eq!(core.page_count() as usize, counts.len());
        let visible = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        let mut text = String::new();
        for (page, &count) in core.pages.iter().zip(counts) {
            assert!(page.iter().all(|l| l.recorded_slot.is_some()));
            let body = visible(&page.iter().map(PageTextLine::text).collect::<String>());
            assert_eq!(body.chars().count(), count);
            text.push_str(&body);
        }
        assert!(text == visible(&core.plain_text()));
        if borders != 0 {
            let rules = core.recorded_rule_borders(1).unwrap();
            assert_eq!(rules.len(), borders);
            assert!(rules.iter().all(|s| s.visible && s.reference_backed));
            let slots = &core.pages[0];
            let title = slots[0].recorded_slot.unwrap();
            let date = slots[1].recorded_slot.unwrap();
            assert!(slots[2].recorded_slot.unwrap().placement().x < title.placement().x);
            assert!(title.placement().x < date.placement().x);
            assert_eq!(
                title.font_size(slots[0].text()).px,
                hundredth_millimeters_to_css_px(423)
            );
            assert_eq!(
                date.placement().y,
                f64::from(hundredth_millimeters_to_css_px(1000 + 423 + 55))
            );
        } else {
            assert!(core.recorded_rule_borders(1).is_none());
            let title = &core.pages[0][1];
            let slot = title.recorded_slot.unwrap();
            assert_eq!(
                slot.font_size(title.text()).px,
                hundredth_millimeters_to_css_px(1270)
            );
            assert_eq!(
                slot.placement().y,
                f64::from(hundredth_millimeters_to_css_px(3000 + 8 * 592 + 124))
            );
        }
    }
}

#[test]
fn recorded_paired_grid_uses_one_sheet_for_both_panels_when_available() {
    let path = local_samples_dir().join("raihoumemo01.jtt");
    if !path.exists() {
        return;
    }
    let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
    assert_eq!(core.page_count(), 1);
    assert!(core.has_paired_grid() && core.has_recorded_boxes());
    let visible = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let body = visible(
        &core.pages[0]
            .iter()
            .map(PageTextLine::text)
            .collect::<String>(),
    );
    assert_eq!(body.chars().count(), 128);
    assert!(body == visible(&core.plain_text()));
    let titles = core.pages[0]
        .iter()
        .filter_map(|l| {
            let slot = l.recorded_slot?;
            (slot.font_size(l.text()).px == hundredth_millimeters_to_css_px(881))
                .then(|| slot.placement())
        })
        .collect::<Vec<_>>();
    assert_eq!(titles.len(), 2);
    assert_eq!(titles[0].y, titles[1].y);
    assert!(
        (titles[1].x - titles[0].x - f64::from(hundredth_millimeters_to_css_px(12850))).abs()
            < 0.001
    );
    let slots = &core.page_box_text(core.page_layout(), 1).unwrap().slots;
    assert_eq!(slots.len(), 6);
    assert_eq!(
        slots
            .iter()
            .map(|s| visible(&s.text).chars().count())
            .sum::<usize>(),
        20
    );
    let rules = core.recorded_rule_borders(1).unwrap();
    assert_eq!(rules.len(), 280);
    assert_eq!(rules.iter().filter(|s| s.dashed).count(), 6);
    for half in rules.as_chunks::<140>().0 {
        let bottom = half
            .iter()
            .filter(|s| s.direction == "right")
            .map(|s| s.points[1])
            .reduce(f32::max)
            .unwrap();
        assert_eq!(
            bottom,
            hundredth_millimeters_to_css_px(2000 + 13471 - 17 + 202)
        );
    }
    let svg = core.render_page_svg(0).unwrap();
    let layers = core.get_page_layer_tree(0).unwrap();
    assert!(
        !svg.contains("rjtd-visual-list-raster-diagnostic")
            && !svg.contains("rjtd-title-rounded-frame")
    );
    assert!(
        layers.contains(r#""placementProven":true,"renderable":false,"sourcePath":"/VisualList""#)
    );
    assert_eq!(
        layers
            .matches(r#""projectionKind":"recorded-frame-text-candidate""#)
            .count(),
        6
    );
    assert_eq!(svg.matches("class=\"rjtd-recorded-picture\"").count(), 4);
    for (n, id) in [10, 1, 6, 0].into_iter().enumerate() {
        assert!(core.recorded_picture_frame(id));
        assert!(layers.contains(&format!(r#""frameId":{id},"embeddingIndex":{}"#, n + 1)));
    }
}

#[test]
fn recorded_grouped_mixed_frame_flags_keep_the_original_outline_when_available() {
    for name in [
        "justsystems-20120223023553-jp-just-finance-j200103.jtd",
        "justsystems-20120223023600-jp-just-finance-j200203c.jtd",
        "justsystems-20120223023906-jp-just-finance-j200003c.jtd",
        "justsystems-20120223023912-jp-just-finance-j200103c.jtd",
        "justsystems-20120223023916-jp-just-finance-j200203.jtd",
    ] {
        let path = local_samples_dir().join(name);
        if !path.exists() {
            continue;
        }
        let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        let svg = core.render_page_svg(0).unwrap();
        assert_eq!(svg.matches("rjtd-recorded-outline").count(), 1, "{name}");
        assert!(!svg.contains("rjtd-title-rounded-frame"), "{name}");
        assert_eq!(
            core.get_page_layer_tree(0)
                .unwrap()
                .matches("recordedFrameOutline")
                .count(),
            1,
            "{name}"
        );
    }
}

#[test]
fn recorded_grouped_drawings_keep_arrow_heads_and_colored_paths_when_available() {
    for (name, pages, outlines) in [
        (
            "ichitaro-20030316045013-success-002-success_data-resume.jtd",
            &[2][..],
            2,
        ),
        (
            "ichitaro-20030316043238-success-001-success_data-iwata_file.jtd",
            &[1, 3, 12][..],
            28,
        ),
    ] {
        let path = local_samples_dir().join(name);
        if !path.exists() {
            continue;
        }
        let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        for &page in pages {
            let svg = core.render_page_svg(page).unwrap();
            let layer = core.get_page_layer_tree(page).unwrap();
            assert_eq!(svg.matches("rjtd-recorded-outline").count(), outlines);
            assert_eq!(layer.matches("recordedFrameOutline").count(), outlines);
            if outlines == 2 {
                assert_eq!(svg.matches("rjtd-recorded-connector").count(), 3);
                assert_eq!(layer.matches("recordedFrameConnector").count(), 3);
            } else {
                assert!(svg.contains(r##"stroke="#660000""##));
                assert!(svg.contains(r##"fill="#996633""##));
                assert_eq!(svg.matches("<linearGradient ").count(), 1);
                assert!(layer.contains(r##""verticalGradientEnd":"#ccffff""##));
                assert!(layer.contains(r##""strokeColor":"#660000""##));
            }
        }
        let first = core.render_page_svg(0).unwrap();
        assert!(!first.contains("rjtd-recorded-outline"));
    }
}

#[cfg(feature = "bitmap-images")]
#[test]
fn recorded_stacked_sheet_uses_both_faces_and_the_correct_picture_payloads_when_available() {
    let path =
        local_samples_dir().join("ichitaro-20030706233629-success-003-success_data-dousoukai.jtd");
    if !path.exists() {
        return;
    }
    let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
    assert_eq!(core.page_count(), 1);
    assert_eq!(core.sheet_panels(), Some(("stacked-flow", 2)));
    let svg = core.render_page_svg(0).unwrap();
    let ops = core.get_page_layer_tree(0).unwrap();
    assert_eq!(svg.matches("rjtd-recorded-picture").count(), 6);
    assert_eq!(ops.matches("EmbeddedPress+GCI").count(), 1);
    assert_eq!(ops.matches(r#""transform":[-1,0,0,-1,"#).count(), 2);
    assert_eq!(ops.matches(r#""transform":[1,0,0,-1,"#).count(), 1);
    assert!(ops.contains(r#"Contents","frameId":0,"embeddingIndex":2"#));
    assert!(!svg.contains("rjtd-visual-list-raster-diagnostic"));
    assert!(svg.contains(r##"fill="#ffff00" stroke="#ff0000""##));
    assert_eq!(ops.matches("recordedFrameOutline").count(), 1);
    // Do not infer a two-face sheet from the page count alone.
    let mut doc = core.document.clone();
    doc.raw_streams.retain(|s| s.name() != "/PaperMark");
    assert_ne!(
        DocumentCore::from_document(doc).sheet_panels(),
        Some(("stacked-flow", 2))
    );
}

#[test]
fn recorded_illustrations_follow_flat_slots_and_preserve_foreground_when_available() {
    for (name, paths) in [
        (
            "ichitaro-20030422200204-success-002-success_data-kafun.jtd",
            &[(6, 158), (15, 114), (16, 114)][..],
        ),
        (
            "ichitaro-20030326021145-success-002-success_data-tounyou.jtd",
            &[
                (17, 10),
                (3, 82),
                (4, 109),
                (5, 25),
                (10, 42),
                (11, 75),
                (16, 2),
                (20, 41),
            ][..],
        ),
    ] {
        let file = local_samples_dir().join(name);
        if !file.exists() {
            continue;
        }
        let core = DocumentCore::from_bytes(&fs::read(file).unwrap()).unwrap();
        let svg = core.render_page_svg(0).unwrap();
        let layer = core.get_page_layer_tree(0).unwrap();
        let n = paths.iter().map(|&(_, n)| n).sum::<usize>();
        assert_eq!(svg.matches("rjtd-recorded-outline").count(), n);
        assert_eq!(layer.matches("recordedFrameOutline").count(), n);
        let mut last = 0;
        for &(id, count) in paths {
            let key = format!(r#"class="rjtd-recorded-outline" data-frame-id="{id}""#);
            assert_eq!(svg.matches(&key).count(), count);
            let pos = svg.find(&key).unwrap();
            assert!(pos > last);
            last = pos;
        }
        if name.ends_with("-kafun.jtd") {
            assert!(
                svg.find("rjtd-recorded-outline").unwrap()
                    < svg.find("rjtd-recorded-frame").unwrap()
            );
            assert!(
                svg.find("rjtd-recorded-frame").unwrap()
                    < svg.find("rjtd-recorded-picture").unwrap()
            );
            assert_eq!(layer.matches(r#""gradient":{"kind":"linear""#).count(), 84);
        } else {
            assert_eq!(
                layer
                    .matches(r#""gradient":{"kind":"radial","units":"userSpaceOnUse""#)
                    .count(),
                30
            );
            assert!(layer.contains(
                r##""gradient":{"kind":"radial","center":[1,1],"radius":1,"endColor":"#ffffff""##
            ));
            assert_eq!(
                svg.matches(r##"fill="#0000ff" text-decoration="underline""##)
                    .count(),
                3
            );
            assert_eq!(layer.matches(r#""underline":true"#).count(), 3);
            assert!(svg.contains(r##"<stop offset="0%" stop-color="#00cc00"/><stop offset="50%" stop-color="#ff0000"/><stop offset="100%" stop-color="#00cc00"/>"##));
        }
        assert!(
            layer.contains(r#""decoded":false,"geometryDecoded":false,"placementProven":false"#)
        );
    }
}

#[test]
fn mixed_size_heading_and_spacing_keep_the_source_and_caret_when_available() {
    let path =
        local_samples_dir().join("ichitaro-20030316045013-success-002-success_data-resume.jtd");
    if !path.exists() {
        return;
    }
    let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
    assert_eq!(core.page_count(), 3);
    let lines = &core.pages[0];
    let mut previous = None;
    for (i, line) in lines.iter().take(3).enumerate() {
        let slot = line.recorded_slot.unwrap();
        assert_eq!(slot.basis(), "mixed-size-heading-reflow-candidate");
        assert_eq!(line.paragraph_index(), lines[0].paragraph_index());
        if i > 0 {
            assert_eq!(line.char_start(), lines[i - 1].char_end());
        }
        let baseline = slot.placement().y + 0.875 * f64::from(slot.font_size(line.text()).px);
        if let Some(y) = previous.replace(baseline) {
            assert!((baseline - y).abs() < 0.05);
        }
    }
    assert_ne!(lines[3].paragraph_index(), lines[0].paragraph_index());
    let rendered = core
        .pages
        .iter()
        .flatten()
        .map(PageTextLine::text)
        .collect::<String>();
    assert!(
        rendered
            .chars()
            .filter(|c| !c.is_whitespace())
            .eq(core.plain_text().chars().filter(|c| !c.is_whitespace()))
    );
    for (i, line) in lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.recorded_slot.and_then(RecordedSlot::spacing).is_some())
    {
        for offset in line.char_start()..=line.char_end() {
            let cursor = cursor_rect_from_line(core.page_layout, 0, i, line, offset);
            assert_eq!(char_offset_for_x(core.page_layout, line, cursor.x), offset);
        }
    }
    let svg = core.render_page_svg(0).unwrap();
    let layers = core.get_page_layer_tree(0).unwrap();
    let count = svg.matches(r#"data-spacing-candidate="true""#).count();
    assert!(count >= 3);
    assert_eq!(count, layers.matches(r#""spacingCandidate":true"#).count());
}

#[test]
fn fixed_frame_wraps_and_tracked_cell_openings_match_the_source_when_available() {
    let path = local_samples_dir().join("ichitaro-20030228202852-0007-sp-dat-tmogi1_1.jtd");
    if path.exists() {
        let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        let boxes = core.page_box_text(core.page_layout(), 1).unwrap();
        let bytes = raw_stream_bytes(core.document(), LAYOUT_BOX_TEXT_PATH).unwrap();
        let rows = boxes
            .slots
            .iter()
            .filter(|s| s.placement_basis == "frame-line-mark-grid-candidate")
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 21);
        assert!(rows.windows(2).all(
            |p| p[0].y < p[1].y && p[0].source_span.unit_end() <= p[1].source_span.unit_start()
        ));
        for row in rows {
            let span = &row.source_span;
            assert!(
                bytes[span.byte_start()..span.byte_end()]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|u| u16::from_be_bytes(*u))
                    .eq(row.text.encode_utf16())
            );
            assert!(
                row.text
                    .chars()
                    .map(JapaneseSpacing::half_cells)
                    .sum::<u32>()
                    <= 61
            );
        }
    }
    let path = local_samples_dir().join("ichitaro-20030829031540-success-004-success_data-hyo.jtd");
    if path.exists() {
        let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        assert_eq!(core.page_count(), 1);
        let lines = &core.pages[0];
        assert!(lines.iter().all(|l| {
            l.recorded_slot
                .is_some_and(|s| s.basis() == "tracked-cell-pitch-candidate")
        }));
        assert!(
            lines
                .iter()
                .flat_map(|l| l.text().chars())
                .eq(core.plain_text().chars().filter(|c| *c != '\n'))
        );
        let borders = core.recorded_rule_borders(1).unwrap();
        assert!(borders.iter().any(|s| s.visible && s.reference_backed));
        assert!(
            core.render_page_svg(0)
                .unwrap()
                .contains("rjtd-native-rule-borders")
        );
    }
}

#[test]
fn named_paragraphs_place_the_label_and_value_on_one_baseline_when_available() {
    let path = local_samples_dir()
        .join("ichitaro-20030415170937-success-001-success_data-fujimoto_file.jtd");
    if !path.exists() {
        return;
    }
    let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
    let named = core.pages[0]
        .iter()
        .filter(|l| {
            l.recorded_slot
                .is_some_and(|s| s.basis() == "named-paragraph-spacing-candidate")
        })
        .collect::<Vec<_>>();
    // Unset and reset faces inherit the paragraph face. Explicit
    // half-width numerals and smaller body text keep their own IDs.
    let svg = core.render_page_svg(0).unwrap();
    let tag = |start: usize| {
        let marker = format!(r#"data-source-unit-start="{start}""#);
        svg.split("<text ")
            .filter_map(|s| s.split_once('>'))
            .map(|(s, _)| s)
            .find(|s| s.contains(&marker))
            .unwrap()
    };
    for start in [403, 494, 499] {
        assert!(tag(start).contains(r#"data-font-id-candidate="2""#));
        assert!(tag(start).contains("Hiragino Kaku Gothic StdN"));
    }
    for start in [490, 497] {
        assert!(tag(start).contains(r#"data-font-id-candidate="4""#));
        assert!(tag(start).contains(&escape_xml("'ＤＦ特太ゴシック体', 'MS Gothic'")));
        assert!(!tag(start).contains("Hiragino Kaku Gothic StdN"));
    }
    assert!(tag(593).contains(r#"data-font-id-candidate="3""#));
    let first = named[0].recorded_slot.unwrap().placement();
    let second = named[1].recorded_slot.unwrap().placement();
    assert_eq!(named[0].paragraph_index(), named[1].paragraph_index());
    assert_eq!(named[0].char_end(), named[1].char_start());
    assert_eq!(first.y, second.y);
    assert!(
        (first.x
            - f64::from(core.page_layout.margin_left_px())
            - f64::from(hundredth_millimeters_to_css_px(1410)))
        .abs()
            < 0.01
    );
    assert!(
        (second.x - first.x - f64::from(hundredth_millimeters_to_css_px(2820 - 635))).abs() < 0.01
    );
    let mut baseline = None;
    for l in named
        .iter()
        .take_while(|l| l.paragraph_index() == named[0].paragraph_index())
    {
        let s = l.recorded_slot.unwrap();
        let y = s.placement().y + 0.875 * f64::from(s.font_size(l.text()).px);
        if let Some(last) = baseline.replace(y) {
            assert!((last - y).abs() < 0.05);
        }
    }
}

#[test]
fn applied_sections_preserve_blank_lines_and_empty_cells_when_available() {
    let folder = local_samples_dir().join("ichitaro-source-y-probe/corpus/baseline-sweep");
    for (name, count, first, step) in [
        ("081_plain_paragraph_line_spacing_plus", 12, 27, 637),
        ("082_plain_paragraph_font_size_plus", 12, 640, 568),
        ("066_empty_cells", 6, 0, 425),
    ] {
        let f = folder.join(format!("{name}.jtd"));
        if !f.exists() {
            continue;
        }
        let core = DocumentCore::from_bytes(&fs::read(f).unwrap()).unwrap();
        assert_eq!(core.page_count(), 1);
        let lines = &core.pages[0];
        assert_eq!(lines.len(), count);
        let top = |i: usize| lines[i].recorded_slot.unwrap().placement().y;
        assert!((top(0) - f64::from(hundredth_millimeters_to_css_px(2469 + first))).abs() < 0.01);
        assert!((top(1) - top(0) - f64::from(hundredth_millimeters_to_css_px(step))).abs() < 0.01);
        assert!(
            lines
                .iter()
                .all(|l| l.recorded_slot.unwrap().basis() == "section-line-height-candidate")
        );
        assert_eq!(
            core.render_page_svg(0).unwrap().matches("<text ").count(),
            count
        );
        if name.starts_with("066") {
            assert_eq!(top(1), top(2));
            assert!(top(2) < top(3) && top(3) < top(4));
        }
    }
    let path = folder.join("074b_table_near_page_bottom_no_split.jtd");
    if path.exists() {
        let core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
        assert_eq!(core.page_count(), 2);
        let tail = core.pages[1].last().unwrap().recorded_slot.unwrap();
        assert!(!tail.uses_cell_baseline());
    }
}

#[test]
fn classic_source_line_requires_unedited_text_and_no_forced_breaks_when_available() {
    let path = local_samples_dir().join("ichitaro-20030228202852-0007-sp-dat-tmogi1_1.jtd");
    if !path.exists() {
        return;
    }
    let mut core = DocumentCore::from_bytes(&fs::read(path).unwrap()).unwrap();
    let layout = core.page_layout();
    let mode = core.writing_mode();
    let saved = classic_paragraph(&core.document, layout, mode);
    let (index, slot) = saved.unwrap();
    let lines = core.pages[0]
        .iter()
        .filter(|l| l.paragraph_index() == Some(index))
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text().chars().count(), 44);
    assert_eq!(lines[0].recorded_slot, Some(slot));
    let wrap = LineWrap::for_document(&core.document, layout, mode);
    assert!(wrap.for_source_line(saved, index, &[10]).1.is_none());
    assert!(wrap.for_source_line(saved, index + 1, &[]).1.is_none());
    let check_shape = |core: &DocumentCore| {
        let shape = page_construction_shape(&core.document, layout, mode).unwrap();
        assert_eq!(shape.pages, core.pages.len());
        assert_eq!(shape.lines, core.pages.iter().map(Vec::len).sum::<usize>());
    };
    check_shape(&core);
    core.set_paragraph_text(index, "甲".repeat(44)).unwrap();
    core.refresh_pages();
    assert!(classic_paragraph(&core.document, layout, mode).is_none());
    assert!(
        core.pages
            .iter()
            .flatten()
            .filter(|l| l.paragraph_index() == Some(index))
            .count()
            > 1
    );
    check_shape(&core);
}
