//! Older sheets encode a bottom border separately from the mid-line rule.
//! Its path and every open cell must agree with independent 0030 records.
use super::*;
use crate::table_grid::{NativeRuleBorderSegment, recorded_rule_border_segment};
use rjtd_core::document_text::DocumentTextStyleResolver;

#[derive(Debug, Clone)]
pub(super) struct RuleRow {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) left: u32,
    pub(super) width: u32,
    pub(super) top: u32,
}

#[derive(Debug, Clone)]
pub(super) struct SheetRules {
    pub(super) rows: Vec<RuleRow>,
    pub(super) compact: bool,
    pub(super) font: u16,
    pub(super) pitch: u32,
}

impl DocumentCore {
    pub(crate) fn recorded_rule_borders(
        &self,
        page: usize,
    ) -> Option<Vec<NativeRuleBorderSegment>> {
        let rules = self.recorded_layout.as_ref()?.rules.as_ref()?;
        if page != 1 {
            return None;
        }
        let resolver =
            crate::document_text_text_style::document_text_style_resolver(&self.document)?;
        let flow = self.document.document_text_flow()?;
        let mut segments = Vec::new();
        for row in &rules.rows {
            rules.append(row, flow, &resolver, &mut segments)?;
        }
        Some(segments)
    }
}

impl SheetRules {
    fn append(
        &self,
        row: &RuleRow,
        flow: &DocumentTextFlow,
        resolver: &DocumentTextStyleResolver,
        out: &mut Vec<NativeRuleBorderSegment>,
    ) -> Option<()> {
        let record = flow.record_at(row.start)?;
        let [extent, 0, inset, pairs @ ..] = record.table_row_header_fields(0)? else {
            return None;
        };
        let cells = flow
            .events_overlapping(row.start..row.end)
            .filter(|e| e.record_class() == Some(0x30))
            .map(|e| (e.raw_words()[4], e.raw_words()[5]));
        let grid = u32::from(*extent);
        let x = |unit: u32| {
            hundredth_millimeters_to_css_px(
                row.left + (u64::from(row.width) * u64::from(unit) / u64::from(grid)) as u32,
            )
        };
        let top = row
            .top
            .checked_sub((self.pitch - u32::from(self.font)) / 2)?;
        let [y0, y, y1] =
            [top, top + self.pitch / 2, top + self.pitch].map(hundredth_millimeters_to_css_px);
        walk(*extent, *inset, pairs, cells, |i, state, at, end| {
            let source = row.start + 9 + i * 2;
            let left = x(at);
            for (property, direction, points) in [
                (1, "up", [left, y0, left, y]),
                (2, "down", [left, y, left, y1]),
                (8, "bottom", [left, y1, x(end), y1]),
            ] {
                if state & u16::from(property) != 0 {
                    out.push(recorded_rule_border_segment(
                        resolver,
                        source,
                        property,
                        direction,
                        points,
                        self.compact,
                    )?);
                }
            }
            Some(())
        })
    }
}

fn walk(
    grid: u16,
    inset: u16,
    pairs: &[u16],
    mut cells: impl Iterator<Item = (u16, u16)>,
    mut emit: impl FnMut(usize, u16, u32, u32) -> Option<()>,
) -> Option<()> {
    let (pairs, tail) = pairs.as_chunks::<2>();
    if !tail.is_empty() || pairs.is_empty() || grid == 0 {
        return None;
    }
    let mut position = inset.checked_add(1)?;
    let mut next_cell = 0;
    for (i, &[state, count]) in pairs.iter().enumerate() {
        let end = position.checked_add(count)?.checked_add(1)?;
        if end > grid {
            return None;
        }
        match state {
            0 | 8 => {}
            0x13 | 0x1b | 0x23 | 0x2b if count == 0 => {
                let half = state >> 4;
                let left = position.checked_sub(half)?;
                if left < next_cell || left > next_cell && cells.next()? != (next_cell, left) {
                    return None;
                }
                next_cell = position.checked_add(half)?;
                if next_cell > grid {
                    return None;
                }
            }
            _ => return None,
        }
        emit(i, state, u32::from(position), u32::from(end))?;
        position = end;
    }
    if position != grid
        || (next_cell < grid && cells.next()? != (next_cell, grid))
        || cells.next().is_some()
    {
        return None;
    }
    Some(())
}

#[test]
fn recorded_rules_cross_check_cell_widths_and_terminal_position() {
    let walk_row = |grid, pairs: &[u16], cells: &[(u16, u16)]| {
        let mut spans = Vec::new();
        walk(grid, 0, pairs, cells.iter().copied(), |_, s, a, b| {
            spans.push((s, a, b));
            Some(())
        })?;
        Some(spans)
    };
    let pairs = [0x1b, 0, 8, 4, 0x13, 0];
    let cells = [(2, 6)];
    assert_eq!(
        walk_row(8, &pairs, &cells),
        Some(vec![(27, 1, 2), (8, 2, 7), (19, 7, 8)])
    );
    assert!(walk_row(7, &pairs, &cells).is_none());
    assert!(walk_row(9, &pairs, &cells).is_none());
    assert!(walk_row(8, &pairs, &[(2, 5)]).is_none());
    assert!(walk_row(8, &pairs, &[(2, 6), (7, 8)]).is_none());
    assert!(walk_row(8, &[0x1b, 0, 8, 4, 0x17, 0], &cells).is_none());
    assert!(walk_row(8, &[0x1b, 0, 8, 4, 0x13], &cells).is_none());
    assert!(walk_row(8, &[8, u16::MAX], &cells).is_none());
    assert!(walk_row(8, &[8, 5, 0, 0], &[(0, 8)]).is_some());
}
