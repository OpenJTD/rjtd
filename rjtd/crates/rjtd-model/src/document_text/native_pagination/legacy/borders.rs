//! Older sheets encode a bottom border separately from the mid-line rule.
//! Its path and every open cell must agree with independent 0030 records.
use super::*;
pub(super) use crate::table_grid::RecordedRuleProfile;
use crate::table_grid::{NativeRuleBorderSegment, recorded_rule_border_segment};
use rjtd_core::document_text::DocumentTextStyleResolver;

#[derive(Debug, Clone)]
pub(super) struct RuleRow {
    pub(super) page: usize,
    pub(super) height: u16,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) left: u32,
    pub(super) width: u32,
    pub(super) top: u32,
}

#[derive(Debug, Clone)]
pub(super) struct SheetRules {
    pub(super) rows: Vec<RuleRow>,
    pub(super) profile: RecordedRuleProfile,
    pub(super) gap: u32,
}

#[derive(Debug, Clone)]
pub(super) enum Rules {
    Sheets(SheetRules),
    Section {
        page: usize,
        cells: Vec<RecordedTableCell>,
        strokes: Option<SheetRules>,
    },
    Reports(reports::ReportRules),
}

impl DocumentCore {
    pub(crate) fn recorded_rule_borders(
        &self,
        page: usize,
    ) -> Option<Vec<NativeRuleBorderSegment>> {
        let rules = self.recorded_layout.as_ref()?.rules.as_ref()?;
        let resolver =
            crate::document_text_text_style::document_text_style_resolver(&self.document)?;
        let rules = match rules {
            Rules::Sheets(sheet) => sheet,
            Rules::Section { strokes, .. } => strokes.as_ref()?,
            Rules::Reports(rows) => return rows.segments(page, &resolver),
        };
        rules.segments(page, self.document.document_text_flow()?, &resolver)
    }
}

// A font size and face reset can persist past the preceding text into
// the next row header. Never interpret visibility overrides as defaults.
fn section_default(
    key: u8,
    value: Option<rjtd_core::document_text::DocumentTextStyleTypedValue>,
) -> bool {
    use rjtd_core::document_text::DocumentTextStyleTypedValue::U16;
    matches!(
        (key, value),
        (_, None) | (2, Some(U16(0))) | (3, Some(U16(0xffff)))
    )
}

impl SheetRules {
    pub(super) fn segments(
        &self,
        page: usize,
        flow: &DocumentTextFlow,
        resolver: &DocumentTextStyleResolver,
    ) -> Option<Vec<NativeRuleBorderSegment>> {
        let mut segments = Vec::new();
        let start = self.rows.partition_point(|row| row.page < page);
        let mut vertical = Vec::new();
        for row in self.rows[start..].iter().take_while(|row| row.page == page) {
            self.append(row, flow, resolver, &mut segments, &mut vertical)?;
        }
        (vertical.is_empty() && !segments.is_empty()).then_some(segments)
    }

    fn append(
        &self,
        row: &RuleRow,
        flow: &DocumentTextFlow,
        resolver: &DocumentTextStyleResolver,
        out: &mut Vec<NativeRuleBorderSegment>,
        vertical: &mut Vec<u32>,
    ) -> Option<()> {
        let record = flow.record_at(row.start)?;
        let prefix = if self.profile == RecordedRuleProfile::Section {
            // A section leader carries the style and top edge. Data
            // rows carry left, interior and right legs plus bottom edges.
            if record.table_row_header_fields(15).is_some() {
                15
            } else {
                5
            }
        } else if self.profile == RecordedRuleProfile::Tracked
            && record.raw_words().get(4..7) == Some(&[0x24, 1, 1])
        {
            3
        } else {
            0
        };
        let [extent, 0, inset, pairs @ ..] = record.table_row_header_fields(prefix)? else {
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
        let indexed = matches!(
            self.profile,
            RecordedRuleProfile::Indexed
                | RecordedRuleProfile::Paired
                | RecordedRuleProfile::Tracked
        );
        let top = row.top.checked_sub(self.gap / 2)?;
        let pitch = u32::from(row.height) + self.gap;
        let [y0, y, y1] = [top, top + pitch / 2, top + pitch].map(hundredth_millimeters_to_css_px);
        let mut up = Vec::new();
        let mut down = Vec::new();
        let mut corner = None;
        walk(
            *extent,
            *inset,
            pairs,
            cells,
            self.profile,
            |i, state, at, end| {
                let source = row.start + prefix + 9 + i * 2;
                if self.profile == RecordedRuleProfile::Section {
                    // Only the default unstyled series is verified. Hidden
                    // grids can have exactly the same 008f geometry.
                    for key in [1, 2, 3, 4, 5, 6, 7, 8, 12, 15, 16, 17] {
                        if !section_default(
                            key,
                            resolver.uniform_optional_value_in_range(source, source + 1, key)?,
                        ) {
                            return None;
                        }
                    }
                }
                if indexed {
                    if state & 1 != 0 {
                        up.push(at);
                    }
                    if state & 2 != 0 {
                        down.push(at);
                    }
                    // A marked left/right pair must agree with both
                    // vertical legs. Only straight centerlines are drawn.
                    use rjtd_core::document_text::DocumentTextStyleTypedValue::U8;
                    match state >> 8 {
                        1 => {
                            let side = (state & 3) as u8;
                            if corner.replace(side).is_some()
                                || resolver.uniform_value_in_range(source, source + 1, 9)
                                    != Some(U8(side))
                            {
                                return None;
                            }
                        }
                        2 => {
                            let side = corner.take()?;
                            if pairs.get(2 * i + 2)? != &(0x10 | u16::from(side))
                                || resolver.uniform_value_in_range(source, source + 1, 10)
                                    != Some(U8(side))
                            {
                                return None;
                            }
                        }
                        _ if corner.is_some() && state != 0x14 => return None,
                        _ => {}
                    }
                }
                let left = x(at);
                for (bit, property, direction, points) in [
                    (1, 1, "up", [left, y0, left, y]),
                    (2, 2, "down", [left, y, left, y1]),
                    (4, 3, "right", [left, y, x(end), y]),
                    (8, 8, "bottom", [left, y1, x(end), y1]),
                ] {
                    if state & bit != 0 {
                        out.push(recorded_rule_border_segment(
                            resolver,
                            source,
                            property,
                            direction,
                            points,
                            self.profile,
                        )?);
                    }
                }
                Some(())
            },
        )?;
        if indexed {
            if corner.is_some() || up != *vertical {
                return None;
            }
            *vertical = down;
        }
        Some(())
    }
}

// A mid-line horizontal run reserves its entire length. Its final
// half-strip can overlap the next joint. Bottom rules leave cells open.
// A gap in a mid-line rule (e.g. for a page number) must own a real cell.
pub(super) fn walk(
    grid: u16,
    inset: u16,
    pairs: &[u16],
    cells: impl Iterator<Item = (u16, u16)>,
    profile: RecordedRuleProfile,
    mut emit: impl FnMut(usize, u16, u32, u32) -> Option<()>,
) -> Option<()> {
    let indexed = matches!(
        profile,
        RecordedRuleProfile::Indexed | RecordedRuleProfile::Paired | RecordedRuleProfile::Tracked
    );
    let mut cells = cells.peekable();
    // On the paired 0902 sheets each rule-only row still has a single
    // empty 0030. It cannot stand for any actual opening.
    if profile == RecordedRuleProfile::Paired && cells.peek() == Some(&(0, 0)) {
        cells.next()?;
        if cells.peek().is_some() {
            return None;
        }
    }
    let form = profile == RecordedRuleProfile::Form;
    let report = profile == RecordedRuleProfile::Report;
    let (pairs, tail) = pairs.as_chunks::<2>();
    if !tail.is_empty() || pairs.is_empty() || grid == 0 {
        return None;
    }
    let mut position = inset.checked_add(1)?;
    let mut next_cell = 0;
    let mut horizontal = false;
    for (i, &[state, count]) in pairs.iter().enumerate() {
        let mut end = position.checked_add(count)?.checked_add(1)?;
        // One report writer includes a terminal unit of blank padding.
        // Only discard it after the final unpainted run.
        if report && state == 0 && i + 1 == pairs.len() && end.checked_sub(1) == Some(grid) {
            end = grid;
        }
        if end > grid {
            return None;
        }
        let half = match (indexed, state) {
            (_, 0 | 8) => 0,
            (false, 0x21 | 0x22) if report && count == 0 => 2,
            (false, 0x13 | 0x1b | 0x23 | 0x2b) if count == 0 => state >> 4,
            (true, 0x11..=0x13 | 0x15 | 0x16 | 0x115 | 0x116 | 0x214) if count == 0 => 1,
            // The joining rule has both vertical legs and one right step.
            (true, 0x17) if profile == RecordedRuleProfile::Tracked && count == 0 => 1,
            (true, 0x14) => 1,
            _ => return None,
        };
        if half != 0 {
            let left = position.checked_sub(half)?;
            let double = report
                && state == 0x2b
                && i > 0
                && pairs[i - 1] == [0x1b, 0]
                && position == next_cell;
            if left < next_cell && !horizontal && !double {
                return None;
            }
            if left > next_cell {
                let (a, b) = cells.next()?;
                // Narrow form dividers use either the near edge or the
                // center as the preceding cell's end. The next cell always
                // begins on the far side, independent of that choice.
                if a != next_cell || !(b == left || form && half == 1 && b == position) {
                    return None;
                }
            }
            let limit = if state & 4 != 0 { end } else { position };
            next_cell = limit.checked_add(half)?;
            if next_cell > grid {
                return None;
            }
        }
        horizontal = state & 4 != 0;
        emit(i, state, u32::from(position), u32::from(end))?;
        position = end;
    }
    if position != grid {
        return None;
    }
    if next_cell < grid {
        match cells.next() {
            Some(cell) if cell == (next_cell, grid) => {}
            None if form && next_cell + 1 == grid => {}
            // An empty report divider contains no cell or visible text.
            None if report && next_cell == 0 => {}
            _ => return None,
        }
    }
    if cells.next().is_some() {
        return None;
    }
    Some(())
}

#[test]
fn recorded_rules_cross_check_cell_widths_and_terminal_position() {
    let walk_row = |grid, pairs: &[u16], cells: &[(u16, u16)]| {
        let mut spans = Vec::new();
        walk(
            grid,
            0,
            pairs,
            cells.iter().copied(),
            RecordedRuleProfile::Compact,
            |_, s, a, b| {
                spans.push((s, a, b));
                Some(())
            },
        )?;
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

#[test]
fn recorded_indexed_rules_require_a_cell_at_every_opening() {
    let check = |pairs: &[u16], cells: &[(u16, u16)]| {
        walk(
            16,
            2,
            pairs,
            cells.iter().copied(),
            RecordedRuleProfile::Indexed,
            |_, _, _, _| Some(()),
        )
    };
    let top = [0x16, 0, 0x14, 7, 0x12, 0, 0, 2];
    let bottom = [0x15, 0, 0x14, 1, 0, 3, 0x14, 1, 0x11, 0, 0, 2];
    let plain = [(0, 2), (13, 16)];
    let footer = [(0, 2), (7, 9), (13, 16)];
    assert!(check(&top, &plain).is_some());
    assert!(check(&bottom, &footer).is_some());
    assert!(check(&top, &footer).is_none());
    assert!(check(&bottom, &plain).is_none());
    assert!(check(&bottom, &[(0, 2), (7, 10), (13, 16)]).is_none());
    assert!(check(&[0x16, 0, 0x114, 7, 0x12, 0, 0, 2], &plain).is_none());
}

#[test]
fn recorded_form_edges_keep_the_far_side_and_only_omit_a_one_unit_tail() {
    let check = |grid, cells: &[(u16, u16)]| {
        walk(
            grid,
            0,
            &[0x13, 0, 0, 49, 0x13, 0, 0, 156, 0x13, 0, 0, grid - 211 - 1],
            cells.iter().copied(),
            RecordedRuleProfile::Form,
            |_, _, _, _| Some(()),
        )
    };
    assert!(check(212, &[(2, 52), (53, 210)]).is_some());
    assert!(check(212, &[(2, 51), (53, 209), (211, 212)]).is_some());
    assert!(check(212, &[(2, 50), (53, 210)]).is_none());
    assert!(check(212, &[(2, 51), (54, 210)]).is_none());
    assert!(check(213, &[(2, 51), (53, 209)]).is_none());
}

#[test]
fn recorded_paired_rules_only_admit_empty_markers_on_closed_rows() {
    let check = |p: &[u16], cells: &[(u16, u16)]| {
        walk(
            106,
            0,
            p,
            cells.iter().copied(),
            RecordedRuleProfile::Paired,
            |_, _, _, _| Some(()),
        )
    };
    let closed = [0x16, 0, 0x14, 102, 0x12, 0];
    let open = [0x13, 0, 0, 102, 0x13, 0];
    assert!(check(&closed, &[(0, 0)]).is_some());
    assert!(check(&closed, &[(0, 0), (0, 0)]).is_none());
    assert!(check(&closed, &[(2, 104)]).is_none());
    assert!(check(&open, &[(0, 0)]).is_none());
    assert!(check(&open, &[(2, 104)]).is_some());
}

#[test]
fn recorded_report_rules_check_terminal_blank_and_double_boundaries() {
    let accepts = |grid, pairs: &[u16], cells: &[(u16, u16)]| {
        walk(
            grid,
            0,
            pairs,
            cells.iter().copied(),
            RecordedRuleProfile::Report,
            |_, _, _, _| Some(()),
        )
        .is_some()
    };
    assert!(accepts(226, &[8, 217, 8, 5, 0, 1], &[(0, 226)]));
    assert!(!accepts(226, &[8, 217, 8, 5, 8, 1], &[(0, 226)]));
    assert!(!accepts(226, &[8, 217, 8, 5, 0, 2], &[(0, 226)]));
    let paired = [0x1b, 0, 8, 12, 0x1b, 0, 0x2b, 0, 8, 41, 0x13, 0];
    assert!(accepts(60, &paired, &[(2, 14), (18, 58)]));
    assert!(!accepts(60, &paired, &[(2, 14), (17, 58)]));
    assert!(!accepts(60, &paired, &[]));
    assert!(accepts(190, &[8, 175, 0, 12], &[]));
}

#[test]
fn section_rules_require_neutral_styles() {
    use rjtd_core::document_text::DocumentTextStyleTypedValue::{U8, U16};
    assert!(section_default(1, None));
    assert!(section_default(2, Some(U16(0))));
    assert!(section_default(3, Some(U16(0xffff))));
    assert!(!section_default(2, Some(U16(370))));
    assert!(!section_default(7, Some(U8(1))));
    assert!(!section_default(4, Some(U8(1))));
    assert!(!section_default(8, Some(U16(4))));
}
