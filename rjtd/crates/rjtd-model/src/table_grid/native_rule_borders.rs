use crate::*;
use rjtd_core::document_text::DocumentTextStyleTypedValue;

/// Nominal source-page ruled bands, not logical cells or printer corner glyphs.
#[derive(Debug, Clone)]
pub(crate) struct NativeRuleBorderSegment {
    pub(crate) points: [f32; 4],
    pub(crate) source_unit: usize,
    pub(crate) direction: &'static str,
    pub(crate) preset: Option<u16>,
    pub(crate) transparency: Option<u8>,
    pub(crate) color: Option<u32>,
    pub(crate) visible: bool,
    pub(crate) stroke: String,
    pub(crate) width: f32,
    pub(crate) dashed: bool,
    pub(crate) reference_backed: bool,
}

/// A matched grid with unsupported paint must not acquire a solid black
/// border merely because its text was placed by the control-table renderer.
pub(crate) enum NativeRulePaint {
    Unverified,
    Projected(Vec<NativeRuleBorderSegment>),
}

impl NativeRulePaint {
    pub(crate) fn into_segments(self) -> Option<Vec<NativeRuleBorderSegment>> {
        match self {
            Self::Unverified => None,
            Self::Projected(segments) => Some(segments),
        }
    }
}

#[cfg(test)]
pub(crate) fn native_rule_border_projection(
    document: &Document,
    layout: PageLayout,
    page_number: usize,
    writing_mode: WritingMode,
) -> Option<Vec<NativeRuleBorderSegment>> {
    native_rule_paint(document, layout, Some(page_number), writing_mode)?.into_segments()
}

pub(crate) fn native_rule_grid_admitted(
    document: &Document,
    layout: PageLayout,
    writing_mode: WritingMode,
) -> bool {
    match native_rule_paint(document, layout, None, writing_mode) {
        Some(NativeRulePaint::Projected(_)) => true,
        Some(NativeRulePaint::Unverified) => {
            empty_grid_placement(document, layout, writing_mode).is_some()
        }
        None => false,
    }
}

// An unrecognized paint preset must not collapse an empty grid and
// move the following paragraphs up. Require independent row and cell
// evidence before admitting line positions. This never admits paint.
fn empty_grid_placement(
    document: &Document,
    layout: PageLayout,
    writing_mode: WritingMode,
) -> Option<()> {
    let tables = document.editable_table_sources()?;
    let [table] = tables.as_slice() else {
        return None;
    };
    let bands = native_rule_bands(document, layout, writing_mode)?;
    empty_bands(table, &bands)
}

fn empty_bands(table: &JtdTableSource, bands: &[NativeRuleBand]) -> Option<()> {
    let (last, body) = bands.split_last()?;
    let (pairs, tail) = body.as_chunks::<2>();
    if !tail.is_empty()
        || pairs.len() != table.rows.len()
        || pairs.is_empty()
        || table.units.start != bands.first()?.range.start
        || table.footer != last.range.start
        || table.units.end != last.range.end
    {
        return None;
    }
    for (row, [boundary, data]) in table.rows.iter().zip(pairs) {
        if row.boundary != boundary.range.start
            || row.data != data.range.start
            || !row.extra_lines.is_empty()
            || row.cells.is_empty()
            || row.cells.len() + 1 != data.xs.len()
            || row.cells.iter().any(|c| {
                !data.range.contains(&c.units.start)
                    || !c.units.is_empty()
                    || !c.continuations.is_empty()
                    || c.spec.rows != 1
                    || c.spec.columns != 1
            })
        {
            return None;
        }
    }
    Some(())
}

pub(crate) fn native_rule_paint(
    document: &Document,
    layout: PageLayout,
    page_number: Option<usize>,
    writing_mode: WritingMode,
) -> Option<NativeRulePaint> {
    native_rule_plan(document, layout, page_number, writing_mode, None)
}

// Structural row evidence survives unsupported paint presets. Collect only
// after validating the same strip extents, line intervals and page placement.
pub(crate) struct NativeRuleBand {
    pub range: std::ops::Range<usize>,
    pub offset: usize,
    pub y: f32,
    pub xs: Vec<f32>,
}

pub(crate) fn native_rule_bands(
    document: &Document,
    layout: PageLayout,
    writing_mode: WritingMode,
) -> Option<Vec<NativeRuleBand>> {
    let mut bands = Vec::new();
    native_rule_plan(document, layout, Some(1), writing_mode, Some(&mut bands))?;
    Some(bands)
}

fn native_rule_plan(
    document: &Document,
    layout: PageLayout,
    page_number: Option<usize>,
    writing_mode: WritingMode,
    mut bands: Option<&mut Vec<NativeRuleBand>>,
) -> Option<NativeRulePaint> {
    if writing_mode.is_vertical() || !layout.has_source_margins() {
        return None;
    }
    let flow = document.document_text_flow()?;
    let rows = flow
        .events()
        .iter()
        .filter(|event| native_rule_parent_offset(event).is_some())
        .collect::<Vec<_>>();
    if rows.len() < 3 {
        return None;
    }
    let top = rows.first()?;
    let top_offset = native_rule_parent_offset(top)?;
    let grid_extent = top.raw_words().get(6 + top_offset).copied()?;
    let left = top.raw_words().get(8 + top_offset).copied()?;
    let words = top.raw_words();
    let strip_end = words.len().checked_sub(6)?;
    let strips = words.get(9 + top_offset..strip_end)?;
    if grid_extent == 0
        || strips.len() < 6
        || !matches!(strips.len() % 4, 0 | 2)
        || words.get(strip_end..strip_end + 2)? != [0xffff, 0]
        || words[5 + top_offset] as usize + 12 + top_offset != words.len()
    {
        return None;
    }
    let terminal_has_run = strips.len().is_multiple_of(4);
    let mut lengths = strips
        .as_chunks::<4>()
        .0
        .iter()
        .map(|strip| strip[3])
        .collect::<Vec<_>>();
    if !terminal_has_run {
        lengths.push(0);
    }
    let mut cursor = u32::from(left);
    let mut centers = Vec::with_capacity(lengths.len());
    for (index, length) in lengths.iter().enumerate() {
        if *length == 0 && (terminal_has_run || index + 1 != lengths.len()) {
            return None;
        }
        centers.push(cursor.checked_add(1)?);
        cursor = cursor.checked_add(2 + u32::from(*length))?;
    }
    // The final strip's run is unused right padding, not another cell width.
    if cursor.checked_add(u32::from(terminal_has_run))? != u32::from(grid_extent) {
        return None;
    }
    let intervals = shanai_lan_line_mark_intervals(document);
    if let Some(requested) = page_number
        && !intervals.iter().any(|interval| {
            native_rule_line_placement(document, layout, interval.record_index)
                .is_some_and(|(page, _, _)| page == requested)
        })
    {
        return None;
    }
    let resolver = document_text_style_resolver(document)?;
    let font = document_default_font_size_px(document)?;
    let unit_px = layout.body_width_px() / f32::from(grid_extent);
    if !unit_px.is_finite() || unit_px <= 0.0 {
        return None;
    }
    let mut paint = if resolver.truncated() || !resolver.diagnostics().is_empty() {
        NativeRulePaint::Unverified
    } else {
        NativeRulePaint::Projected(Vec::new())
    };
    let mut previous_record = None;
    let mut previous_pitch = None;
    for (row_index, row) in rows.iter().enumerate() {
        let words = row.raw_words();
        let offset = native_rule_parent_offset(row)?;
        let row_strip_end = words.len().checked_sub(6)?;
        if words.len() - offset != top.raw_words().len() - top_offset
            || words[4 + offset..9 + offset]
                != [0x8f, top.raw_words()[5 + top_offset], grid_extent, 0, left]
            || words[row_strip_end..row_strip_end + 2] != [0xffff, 0]
        {
            return None;
        }
        let mut pattern = Vec::with_capacity(centers.len());
        for (column, length) in lengths.iter().enumerate() {
            let last = column + 1 == centers.len();
            let strip_offset = 9 + offset + column * 4;
            let state = words[strip_offset];
            pattern.push(state);
            let supported = if row_index == 0 {
                state == if last { 0x12 } else { 0x16 }
            } else if row_index + 1 == rows.len() {
                state == if last { 0x11 } else { 0x15 }
            } else if last {
                state == 0x13
            } else {
                matches!(state, 0x13 | 0x17)
            };
            if !supported
                || words[strip_offset + 1] != 0
                || ((terminal_has_run || !last)
                    && (words[strip_offset + 2] != if state & 4 != 0 { 0x14 } else { 0 }
                        || words[strip_offset + 3] != *length))
            {
                return None;
            }
        }
        let matches = intervals
            .iter()
            .filter(|interval| interval.unit_start == row.unit_start())
            .collect::<Vec<_>>();
        let [interval] = matches.as_slice() else {
            return None;
        };
        if row.unit_end() > interval.unit_end
            || rows
                .get(row_index + 1)
                .is_some_and(|next| interval.unit_end != next.unit_start())
        {
            return None;
        }
        if previous_record.is_some_and(|record| interval.record_index != record + 1) {
            return None;
        }
        previous_record = Some(interval.record_index);
        let (page, top, pitch_mm100) =
            native_rule_line_placement(document, layout, interval.record_index)?;
        let pitch = hundredth_millimeters_to_css_px(u32::from(pitch_mm100));
        if !(APP_FONT_SIZE_PX..=APP_LINE_HEIGHT_PX * 1.25).contains(&pitch)
            || previous_pitch.is_some_and(|previous| previous != pitch_mm100)
        {
            return None;
        }
        previous_pitch = Some(pitch_mm100);
        let y = top + font / 2.0;
        let previous_y = interval
            .record_index
            .checked_sub(1)
            .and_then(|record| native_rule_line_placement(document, layout, record))
            .filter(|(owner, _, _)| *owner == page)
            .map(|(_, top, _)| top + font / 2.0);
        let next_y = native_rule_line_placement(document, layout, interval.record_index + 1)
            .filter(|(owner, _, _)| *owner == page)
            .map(|(_, top, _)| top + font / 2.0);
        if y - pitch / 2.0 < 0.0 || y + pitch / 2.0 > layout.height_px() {
            return None;
        }
        let x_at = |center: u32| layout.margin_left_px() + center as f32 * unit_px;
        if let Some(out) = bands.as_mut() {
            if page_number != Some(page) {
                return None;
            }
            out.push(NativeRuleBand {
                range: interval.unit_start..interval.unit_end,
                offset,
                y,
                xs: centers.iter().copied().map(x_at).collect(),
            });
            continue;
        }
        for (column, state) in pattern.into_iter().enumerate() {
            let source_unit = row.unit_start() + 9 + offset + column * 4;
            let x = x_at(centers[column]);
            for (bit, direction, points) in [
                (
                    1,
                    "up",
                    [
                        x,
                        previous_y
                            .map_or(y - pitch / 2.0, |previous| (previous + y) / 2.0)
                            .max(layout.margin_top_px()),
                        x,
                        y,
                    ],
                ),
                (
                    2,
                    "down",
                    [
                        x,
                        y,
                        x,
                        next_y.map_or(y + pitch / 2.0, |next| (next + y) / 2.0),
                    ],
                ),
                (
                    4,
                    "right",
                    [
                        x,
                        y,
                        layout.margin_left_px()
                            + centers.get(column + 1).copied().unwrap_or(centers[column]) as f32
                                * unit_px,
                        y,
                    ],
                ),
            ] {
                if state & bit != 0
                    && let NativeRulePaint::Projected(segments) = &mut paint
                {
                    let property = match bit {
                        1 => 1,
                        2 => 2,
                        _ => 3,
                    };
                    let Some(segment) = native_rule_border_segment(
                        &resolver,
                        source_unit,
                        property,
                        direction,
                        points,
                    ) else {
                        // Validate the remaining geometry, but never emit a partial grid.
                        paint = NativeRulePaint::Unverified;
                        continue;
                    };
                    if page_number == Some(page) {
                        segments.push(segment);
                    }
                }
            }
        }
    }
    Some(paint)
}

pub(super) fn native_rule_border_segment(
    resolver: &DocumentTextStyleResolver,
    source_unit: usize,
    property: u8,
    direction: &'static str,
    points: [f32; 4],
) -> Option<NativeRuleBorderSegment> {
    border_segment(resolver, source_unit, property, direction, points, None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordedRuleProfile {
    Section,
    Compact,
    Landscape,
    Form,
    Paired,
    Tracked,
    Indexed,
    Report,
}

pub(crate) fn recorded_rule_border_segment(
    resolver: &DocumentTextStyleResolver,
    source_unit: usize,
    property: u8,
    direction: &'static str,
    points: [f32; 4],
    profile: RecordedRuleProfile,
) -> Option<NativeRuleBorderSegment> {
    border_segment(
        resolver,
        source_unit,
        property,
        direction,
        points,
        Some(profile),
    )
}

fn border_segment(
    resolver: &DocumentTextStyleResolver,
    source_unit: usize,
    property: u8,
    direction: &'static str,
    points: [f32; 4],
    profile: Option<RecordedRuleProfile>,
) -> Option<NativeRuleBorderSegment> {
    let value = |id| resolver.uniform_optional_value_in_range(source_unit, source_unit + 1, id);
    let preset = match value(property)? {
        None => None,
        Some(DocumentTextStyleTypedValue::U16(value)) => Some(value),
        _ => return None,
    };
    // Preset paint sizes are bounded renderer approximations, not decoded source units.
    let (width, dashed) = match (profile, preset) {
        (
            None
            | Some(
                RecordedRuleProfile::Form
                | RecordedRuleProfile::Paired
                | RecordedRuleProfile::Tracked,
            ),
            None | Some(0 | 0xffff),
        ) => (0.8, false),
        (None | Some(RecordedRuleProfile::Tracked), Some(3)) => (2.56, false),
        (None | Some(RecordedRuleProfile::Form | RecordedRuleProfile::Paired), Some(4)) => {
            (0.8, true)
        }
        // Report widths are nominal. The visibility bits remain separate
        // from the preset, including on ruled cells with hidden sides.
        (Some(RecordedRuleProfile::Report), None | Some(0 | 1 | 0xffff)) => (0.64, false),
        (Some(RecordedRuleProfile::Report), Some(2)) => (0.96, false),
        // Retain unresolved report styles in the layer tree, without
        // synthesizing a solid stroke or discarding unrelated sides.
        (Some(RecordedRuleProfile::Report), Some(7 | 15)) => (0.0, false),
        (Some(RecordedRuleProfile::Section), None | Some(0)) => (0.8, false),
        // Approximate legacy strokes from the local print profiles.
        // Unknown presets leave the entire legacy grid unpainted.
        (Some(RecordedRuleProfile::Compact), Some(0 | 0xffff)) => (0.32, false),
        (Some(RecordedRuleProfile::Compact | RecordedRuleProfile::Paired), Some(2)) => (0.8, false),
        (Some(RecordedRuleProfile::Compact | RecordedRuleProfile::Paired), Some(3)) => {
            (1.28, false)
        }
        (Some(RecordedRuleProfile::Compact), Some(4)) => (0.32, true),
        (Some(RecordedRuleProfile::Landscape), None | Some(0 | 0xffff)) => (0.64, false),
        (Some(RecordedRuleProfile::Landscape), Some(2)) => (1.28, false),
        (Some(RecordedRuleProfile::Indexed), None | Some(0 | 0xffff)) => (0.96, false),
        (Some(RecordedRuleProfile::Indexed), Some(4)) if property == 8 => (0.96, true),
        _ => return None,
    };
    let (visibility_id, color_id) = if property == 8 {
        (12, 20)
    } else {
        (property + 3, property + 14)
    };
    let transparency = match value(visibility_id)? {
        None => None,
        Some(DocumentTextStyleTypedValue::U8(value @ (0 | 1))) => Some(value),
        Some(DocumentTextStyleTypedValue::U8(255)) if property == 8 => Some(255),
        _ => return None,
    };
    let color = match value(color_id)? {
        None => None,
        Some(DocumentTextStyleTypedValue::U32(value)) => Some(value),
        _ => return None,
    };
    let bgr = match color {
        None | Some(0xffff_ffff) => 0,
        Some(value) if value & 0xff00_0000 == 0 => value,
        _ => return None,
    };
    Some(NativeRuleBorderSegment {
        reference_backed: profile.is_some_and(|p| p != RecordedRuleProfile::Report),
        points,
        source_unit,
        direction,
        preset,
        transparency,
        color,
        visible: width > 0.0 && transparency != Some(1),
        stroke: format!(
            "#{:02x}{:02x}{:02x}",
            bgr & 0xff,
            (bgr >> 8) & 0xff,
            (bgr >> 16) & 0xff
        ),
        width,
        dashed,
    })
}

pub(crate) fn push_native_rule_borders_svg(svg: &mut String, segments: &[NativeRuleBorderSegment]) {
    let reference = segments.iter().any(|s| s.reference_backed);
    svg.push_str(&format!("<g class=\"rjtd-native-rule-borders\" data-projection-kind=\"nativeRuleBorderProjection\" data-source-backed=\"true\" data-reference-backed=\"{reference}\" data-decoded=\"false\" data-geometry-decoded=\"false\" data-paint-decoded=\"false\">"));
    for segment in segments.iter().filter(|segment| segment.visible) {
        let [x0, y0, x1, y1] = segment.points;
        let dash = if segment.dashed {
            let length = segment.width * 4.0;
            format!(r#" stroke-dasharray="{length} {length}""#)
        } else {
            String::new()
        };
        svg.push_str(&format!("<line data-source-unit=\"{}\" data-direction=\"{}\" x1=\"{x0:.3}\" y1=\"{y0:.3}\" x2=\"{x1:.3}\" y2=\"{y1:.3}\" stroke=\"{}\" stroke-width=\"{:.3}\"{dash}/>", segment.source_unit, segment.direction, segment.stroke, segment.width));
    }
    svg.push_str("</g>");
}

pub(crate) fn native_rule_border_layer_json(segment: &NativeRuleBorderSegment) -> String {
    let [x0, y0, x1, y1] = segment.points;
    let blocked = if segment.width == 0.0 {
        r#","paintBlockedReason":"unsupported-rule-preset""#
    } else {
        ""
    };
    format!(
        "{{\"type\":\"line\",\"projectionKind\":\"nativeRuleBorderProjection\",\"sourceBacked\":true,\"referenceBacked\":{},\"decoded\":false,\"geometryDecoded\":false,\"paintDecoded\":false{blocked},\"sourceUnit\":{},\"direction\":\"{}\",\"rawPreset\":{},\"rawTransparency\":{},\"rawColor\":{},\"visible\":{},\"x1\":{x0:.3},\"y1\":{y0:.3},\"x2\":{x1:.3},\"y2\":{y1:.3},\"strokeColor\":\"{}\",\"strokeWidth\":{:.3},\"strokeDasharray\":{}}}",
        segment.reference_backed,
        segment.source_unit,
        segment.direction,
        segment
            .preset
            .map_or("null".into(), |value| value.to_string()),
        segment
            .transparency
            .map_or("null".into(), |value| value.to_string()),
        segment
            .color
            .map_or("null".into(), |value| value.to_string()),
        segment.visible,
        segment.stroke,
        segment.width,
        if segment.dashed {
            let length = segment.width * 4.0;
            format!("[{length},{length}]")
        } else {
            "[]".into()
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpainted_grid_reserves_space_only_for_matching_empty_cells() {
        let bands = [10, 20, 30].map(|start| NativeRuleBand {
            range: start..start + 10,
            offset: 0,
            y: start as f32,
            xs: vec![1., 10.],
        });
        let mut table = JtdTableSource {
            units: 10..40,
            footer: 30,
            trailing_break: false,
            rows: vec![JtdTableRowSource {
                boundary: 10,
                data: 20,
                format: Default::default(),
                geometry: 0,
                extra_lines: vec![],
                cells: vec![JtdTableCellSource {
                    units: 25..25,
                    continuations: vec![],
                    spec: Default::default(),
                }],
            }],
        };
        assert!(empty_bands(&table, &bands).is_some());
        assert!(empty_bands(&table, &bands[..2]).is_none());
        table.rows[0].cells[0].units = 25..26;
        assert!(empty_bands(&table, &bands).is_none());
        table.rows[0].cells[0].units = 35..35;
        assert!(empty_bands(&table, &bands).is_none());
        table.rows[0].cells[0].units = 25..25;
        table.rows[0].cells[0].spec.rows = 2;
        assert!(empty_bands(&table, &bands).is_none());
    }

    #[test]
    #[ignore = "requires private native column-count pairs"]
    fn native_rule_borders_keep_column_widths_and_right_remainders() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../rjtd-testdata/local-samples/native-fixtures");
        for (name, rows, columns, count, end_unit) in [
            ("native-table-005", 2, 1, 19, 159),
            ("table-3x3", 3, 3, 60, 157),
            ("table-2x5", 2, 5, 63, 151),
            ("table-1x3", 1, 3, 22, 157),
            ("table-4x2", 4, 2, 58, 157),
        ] {
            let document =
                parse_document(&std::fs::read(root.join(format!("{name}.jtd"))).unwrap()).unwrap();
            let layout =
                page_layout_with_source_margins(&document, page_layout_from_document(&document));
            let segments =
                native_rule_border_projection(&document, layout, 1, WritingMode::Horizontal)
                    .unwrap();
            assert_eq!(segments.len(), count, "{name}");
            let right = segments
                .iter()
                .map(|segment| segment.points[2])
                .max_by(f32::total_cmp)
                .unwrap();
            let expected =
                layout.margin_left_px() + end_unit as f32 * layout.body_width_px() / 160.0;
            assert!((right - expected).abs() < 0.001, "{name}");
            let top = document
                .document_text_flow()
                .unwrap()
                .events()
                .iter()
                .find(|event| event.record_class() == Some(0x0010))
                .unwrap();
            let mut malformed_bytes = document_text_raw_stream(&document).unwrap().to_vec();
            let run_unit = top.unit_start() + 12;
            let original_length = top.raw_words()[12];
            malformed_bytes[run_unit * 2..run_unit * 2 + 2]
                .copy_from_slice(&(original_length + 1).to_be_bytes());
            let mut malformed = document.clone();
            malformed.document_text_flow = Some(DocumentTextFlow::from_map(
                "/DocumentText",
                &malformed_bytes,
                &map_document_text(&malformed_bytes),
            ));
            assert!(
                native_rule_border_projection(&malformed, layout, 1, WritingMode::Horizontal)
                    .is_none()
            );
            let core = DocumentCore::from_document(document);
            let svg = core.render_page_svg(0).unwrap();
            assert!(!svg.contains("rjtd-column-grid-candidate"), "{name}");
            assert_eq!(
                svg.matches("rjtd-native-control-table-cell").count(),
                rows * columns,
                "{name}"
            );
            let layers = core.get_page_layer_tree(0).unwrap();
            let trailing = core
                .document
                .document_text_flow()
                .unwrap()
                .events()
                .iter()
                .rfind(|event| event.kind() == DocumentTextFlowKind::Text)
                .unwrap();
            let after_text = format!(
                "\"text\":{}",
                json_string(trailing.text().trim_end_matches(['\r', '\n']))
            );
            let after = layers
                .split("{\"type\":\"textRun\",\"bbox\":")
                .find(|part| part.starts_with("{\"x\":") && part.contains(&after_text))
                .unwrap();
            let y = native_rule_body_top_y(&core.document, layout, true, trailing.source_span())
                .unwrap();
            assert!(
                after.starts_with(&format!(
                    "{{\"x\":{:.3},\"y\":{y:.3}",
                    layout.margin_left_px()
                )),
                "{name}"
            );
            assert!(
                segments.iter().all(|segment| y > segment.points[3]),
                "{name}"
            );
            assert_eq!(
                layers.matches("nativeRuleBorderProjection").count(),
                count,
                "{name}"
            );
        }
    }

    #[test]
    fn rule_paint_is_contextual_and_rejects_unknown_or_malformed_values() {
        let resolver = |properties: &[u8]| {
            let mut bytes = vec![0; 32];
            bytes[28..32].copy_from_slice(&1_u32.to_be_bytes());
            bytes.extend([0, b'A']);
            bytes.push(0xfe);
            bytes.extend(properties);
            bytes.extend([0xff, 0]);
            DocumentTextStyleResolver::from_document_text_bytes(&bytes)
        };
        let valid = resolver(&[2, 2, 0, 3, 5, 1, 1, 16, 4, 0, 0, 0, 255]);
        let segment = native_rule_border_segment(&valid, 16, 2, "down", [1., 2., 1., 3.]).unwrap();
        assert!(!segment.visible);
        assert_eq!(segment.stroke, "#ff0000");
        assert_eq!(segment.width, 2.56);
        let json = native_rule_border_layer_json(&segment);
        assert!(json.contains("\"rawColor\":255"));
        assert!(json.contains("\"visible\":false"));
        let mut svg = String::new();
        push_native_rule_borders_svg(&mut svg, &[segment]);
        assert!(!svg.contains("<line"));
        for properties in [
            &[2, 2, 0, 99][..],
            &[2, 1, 3],
            &[5, 1, 2],
            &[5, 1, 0x80],
            &[16, 4, 1, 0, 0, 0],
        ] {
            assert!(
                native_rule_border_segment(&resolver(properties), 16, 2, "down", [0.; 4]).is_none()
            );
        }
    }

    #[test]
    #[ignore = "requires private native border pairs"]
    fn native_rule_borders_preserve_grid_and_apply_directional_paint() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../rjtd-testdata/local-samples/native-fixtures");
        let mut baseline_points = None;
        for (name, visible, width, color, dashed) in [
            ("base", 30, 0.8, "#000000", false),
            ("none", 0, 0.8, "#000000", false),
            ("thick", 30, 2.56, "#000000", false),
            ("red", 30, 0.8, "#ff0000", false),
            ("dashed", 30, 0.8, "#000000", true),
            ("one-edge", 22, 0.8, "#000000", false),
        ] {
            let document = parse_document(
                &std::fs::read(root.join(format!("table-border-{name}.jtd"))).unwrap(),
            )
            .unwrap();
            let layout =
                page_layout_with_source_margins(&document, page_layout_from_document(&document));
            let segments =
                native_rule_border_projection(&document, layout, 1, WritingMode::Horizontal)
                    .unwrap_or_else(|| panic!("border projection rejected {name}"));
            let points = segments
                .iter()
                .map(|segment| segment.points)
                .collect::<Vec<_>>();
            assert_eq!(segments.len(), 30, "{name}");
            if let Some(baseline) = &baseline_points {
                assert_eq!(&points, baseline, "{name}");
            } else {
                baseline_points = Some(points);
            }
            let painted = segments
                .iter()
                .filter(|segment| segment.visible)
                .collect::<Vec<_>>();
            assert_eq!(painted.len(), visible, "{name}");
            assert!(
                painted.iter().all(|segment| segment.width == width
                    && segment.stroke == color
                    && segment.dashed == dashed),
                "{name}"
            );
            assert!(
                native_rule_border_projection(&document, layout, 2, WritingMode::Horizontal)
                    .is_none()
            );
            assert!(
                native_rule_border_projection(&document, layout, 1, WritingMode::VerticalRl)
                    .is_none()
            );
            let core = DocumentCore::from_document(document);
            let after = core
                .document
                .document_text_flow()
                .unwrap()
                .events()
                .iter()
                .rfind(|event| event.kind() == DocumentTextFlowKind::Text)
                .unwrap();
            let after_top =
                native_rule_body_top_y(&core.document, layout, true, after.source_span()).unwrap();
            assert!(
                segments.iter().all(|segment| after_top > segment.points[3]),
                "{name}"
            );
            let svg = core.render_page_svg(0).unwrap();
            let baseline = after_top + document_default_font_size_px(&core.document).unwrap();
            assert!(svg.contains(&format!("y=\"{baseline:.1}\"")), "{name}");
            assert_eq!(svg.matches("data-direction=").count(), visible, "{name}");
            assert_eq!(svg.matches("<line ").count(), visible, "{name}");
            assert!(!svg.contains("rjtd-column-grid-candidate"), "{name}");
            for text in ["A1", "A2", "B1", "B2"] {
                assert_eq!(svg.matches(&format!(">{text}</text>")).count(), 1, "{name}");
            }
            assert_eq!(
                core.get_page_layer_tree(0)
                    .unwrap()
                    .matches("nativeRuleBorderProjection")
                    .count(),
                30,
                "{name}"
            );
        }
    }
}
