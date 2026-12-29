//! Checked compact grids use the same per-record vertical offsets as the
//! leading and trailing paragraphs. X positions use equal-width editor cells.
//! As with the other projections, these are estimates, not printer metrics.
use super::*;
use crate::document_text_text_style::table_run_font;
use crate::table_grid::native_rule_borders::native_rule_border_segment;

pub(super) fn project<'a>(
    document: &'a Document,
    layout: PageLayout,
    lines: &[PageTextLine],
) -> Option<PageTableProjection<'a>> {
    let grids = document.editable_table_sources()?;
    if grids.is_empty() {
        return None;
    }
    let rows = document.checked_line_layout()?;
    let resolver = document_text_style_resolver(document)?;
    let events = document.document_text_flow()?.events();
    let em = document_default_font_size_px(document)?;
    let mut slots = Vec::new();
    let mut borders = Some(Vec::new());
    let mut positions = std::collections::BTreeMap::new();
    for line in lines {
        let i = line.native_line_mark_index?;
        let offset = line.indexed_top_mm100?;
        if positions
            .insert(rows.get(i)?.unit_start, (i, offset))
            .is_some_and(|(_, old)| old != offset)
        {
            return None;
        }
    }
    let word = |unit: usize| {
        let raw = document_text_raw_stream(document)?;
        let off = unit.checked_mul(2)?;
        Some(u16::from_be_bytes(raw.get(off..off + 2)?.try_into().ok()?))
    };
    let y = |n| layout.margin_top_px() + hundredth_millimeters_to_css_px(n);
    for grid in grids {
        let cols = grid.rows.first()?.cells.len();
        let width = layout.body_width_px() / cols as f32;
        let x = |j: usize| layout.margin_left_px() + width * j as f32;
        for (i, row) in grid.rows.iter().enumerate() {
            let Some(&(record, top)) = positions.get(&row.data) else {
                continue;
            };
            let next = grid.rows.get(i + 1).map_or(grid.footer, |r| r.boundary);
            let following = positions.get(&next).map(|p| p.1);
            // At a page transition there is no lower boundary on this sheet.
            let pitch = following.map_or(Some((em * 1.7 * 2540.0 / 96.0) as u32 + 318), |v| {
                v.checked_sub(top)
            })?;
            if pitch == 0 {
                return None;
            }
            let bottom = top.checked_add(pitch)?;
            let mut edge = |at, property, direction, points| {
                if let Some(list) = borders.as_mut() {
                    if let Some(segment) =
                        native_rule_border_segment(&resolver, at, property, direction, points)
                    {
                        list.push(segment);
                    } else {
                        borders = None;
                    }
                }
            };
            for col in 0..=cols {
                let j = 9 + col * 4;
                if word(row.data + j)? & 2 != 0 {
                    edge(row.data + j, 2, "down", [x(col), y(top), x(col), y(bottom)]);
                }
                if col < cols && word(row.boundary + j)? & 4 != 0 {
                    edge(
                        row.boundary + j,
                        3,
                        "right",
                        [x(col), y(top), x(col + 1), y(top)],
                    );
                }
                if col < cols
                    && (next == grid.footer || following.is_none())
                    && word(next + j)? & 4 != 0
                {
                    edge(
                        next + j,
                        3,
                        "right",
                        [x(col), y(bottom), x(col + 1), y(bottom)],
                    );
                }
            }
            for (col, cell) in row.cells.iter().enumerate() {
                if cell.units.is_empty() {
                    continue;
                }
                let a = events.partition_point(|e| e.unit_end() <= cell.units.start);
                let from = x(col) + 6.;
                let to = x(col + cell.spec.columns) - 6.;
                let mut parts = Vec::new();
                let mut total = 0.0f32;
                for event in events[a..]
                    .iter()
                    .take_while(|e| e.unit_start() < cell.units.end)
                {
                    let pad = match event.kind() {
                        DocumentTextFlowKind::Text => 0,
                        DocumentTextFlowKind::Inline => 1,
                        _ => continue,
                    };
                    let text = event.text().trim_end_matches(['\r', '\n']);
                    if text.is_empty() {
                        continue;
                    }
                    let count = text.encode_utf16().count();
                    if event.unit_start() < cell.units.start
                        || event.unit_start() + pad + count > cell.units.end
                    {
                        return None;
                    }
                    let span = event.source_span().subspan_by_units(pad, pad + count);
                    let size = document_text_font_size(&resolver, &span, Some(em)).unwrap_or(
                        DocumentTextFontSize {
                            px: em,
                            basis: "document-view-style-1006-default",
                        },
                    );
                    let length = text
                        .chars()
                        .map(|c| if c.is_ascii() { 0.55 } else { 1. })
                        .sum::<f32>()
                        * size.px;
                    parts.push((text, span, size, length));
                    total += length;
                }
                let available = (to - from).max(1.);
                let factor = (available / total.max(1.)).min(1.);
                let extra = (available - total).max(0.);
                let mut at = from
                    + match cell.spec.alignment {
                        JtdAlignment::Left => 0.,
                        JtdAlignment::Center => extra * 0.5,
                        JtdAlignment::Right => extra,
                    };
                let marker = cell.units.start.checked_sub(12)?;
                for (text, span, size, length) in parts {
                    let natural = parts_anchor(cell.spec.alignment, from, to, at, length, total);
                    slots.push(NativeControlFlowTextSlot {
                        preferred_font: table_run_font(document, &resolver, text, &span),
                        text: text.to_owned(),
                        x: natural.0,
                        text_anchor: natural.1,
                        alignment_basis: "compact-cell-interval",
                        explicit_line_break: false,
                        baseline_y: (y(top) + y(bottom)) * 0.5 + size.px * 0.36,
                        font_size: size,
                        character_style: Some((
                            document_text_character_style(document, &resolver, &span),
                            document_text_foreground_color(&resolver, &span),
                        )),
                        source_span: span,
                        line_mark_record_index: record,
                        page_mark_pitch_mm100: pitch.try_into().ok()?,
                        leading_ascii_space_count: text.chars().take_while(|c| *c == ' ').count(),
                        preceding_header_offset_units: word(marker + 4)?,
                        preceding_header_extent_units: word(marker + 5)?,
                        raw_span_flags: [word(marker + 6)?, word(marker + 7)?],
                        fixed_advance: None,
                        text_length_px: (factor < 1.).then_some(length * factor),
                        word_justification_width_px: None,
                    });
                    at += length * factor;
                }
            }
        }
    }
    Some(PageTableProjection {
        borders,
        rule_flow: (!slots.is_empty()).then_some(NativeControlFlowTextProjection {
            projection_kind: "nativeRuleFlowTextProjection",
            slots,
        }),
        ..Default::default()
    })
}
fn parts_anchor(
    align: JtdAlignment,
    from: f32,
    to: f32,
    at: f32,
    length: f32,
    total: f32,
) -> (f32, &'static str) {
    if length == total {
        match align {
            JtdAlignment::Center => return ((from + to) * 0.5, "middle"),
            JtdAlignment::Right => return (to, "end"),
            _ => {}
        }
    }
    (at, "start")
}
