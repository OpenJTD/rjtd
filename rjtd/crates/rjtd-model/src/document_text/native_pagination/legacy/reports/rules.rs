//! Verify geometry on the concatenated QLST rows, but map every style
//! lookup back to the original unit. A record can straddle two spans.
use super::*;
use crate::table_grid::{NativeRuleBorderSegment, recorded_rule_border_segment};
use borders::RecordedRuleProfile::Report;
use rjtd_core::document_text::DocumentTextStyleResolver;

#[derive(Default)]
pub(super) struct Placement {
    pub(super) anchors: Vec<FrameAnchor>,
    pub(super) rows: Vec<PlacedRow>,
}

pub(super) struct PlacedRow {
    page: usize,
    start: usize,
    top: u32,
    bottom: u32,
}

impl Placement {
    pub(super) fn record(
        &mut self,
        start: usize,
        page: usize,
        top: u32,
        height: u32,
    ) -> Option<()> {
        let bottom = top.checked_add(height)?;
        if let Some(last) = self.rows.last_mut()
            && last.page == page
            && last.start == start
        {
            if last.bottom != top {
                return None;
            }
            last.bottom = bottom;
        } else {
            self.rows.push(PlacedRow {
                start,
                page,
                top,
                bottom,
            });
        }
        Some(())
    }
}

#[derive(Debug, Clone)]
struct Joint {
    source: usize,
    state: u16,
    x: f32,
    right: f32,
}

#[derive(Debug, Clone)]
struct Band {
    top: f32,
    bottom: f32,
    joints: Vec<Joint>,
}

#[derive(Debug, Clone, Default)]
pub(in super::super) struct ReportRules(BTreeMap<usize, Vec<Band>>);

impl ReportRules {
    pub(super) fn read(body: &Body<'_>, sheet: &Sheet, rows: Vec<PlacedRow>) -> Self {
        let mut result = Self::default();
        for placed in rows {
            // Ambiguous rules do not invalidate independently checked text.
            if let Some(band) = Band::checked(body, sheet, &placed) {
                result.0.entry(placed.page).or_default().push(band);
            }
        }
        result
    }
    pub(in super::super) fn segments(
        &self,
        page: usize,
        resolver: &DocumentTextStyleResolver,
    ) -> Option<Vec<NativeRuleBorderSegment>> {
        let mut output = Vec::new();
        for band in self.0.get(&page)? {
            let center = (band.top + band.bottom) * 0.5;
            for j in &band.joints {
                for (bit, direction, points) in [
                    (1, "up", [j.x, band.top, j.x, center]),
                    (2, "down", [j.x, center, j.x, band.bottom]),
                    (8, "bottom", [j.x, band.bottom, j.right, band.bottom]),
                ] {
                    if j.state & bit != 0 {
                        output.push(recorded_rule_border_segment(
                            resolver, j.source, bit as u8, direction, points, Report,
                        )?);
                    }
                }
            }
        }
        (!output.is_empty()).then_some(output)
    }
}

impl Band {
    fn checked(body: &Body<'_>, sheet: &Sheet, placed: &PlacedRow) -> Option<Self> {
        let i = body
            .rows
            .binary_search_by_key(&placed.start, |r| r.start)
            .ok()?;
        let row = &body.rows[i];
        let range = row.grid_fields.as_ref()?;
        let fields = body
            .bytes
            .get(range.start * 2..range.end * 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_be_bytes)
            .collect::<Vec<_>>();
        let &[grid, 0, inset, ref pairs @ ..] = fields.as_slice() else {
            return None;
        };
        let at = |x: u32| {
            hundredth_millimeters_to_css_px(sheet.left + sheet.body_width * x / u32::from(grid))
        };
        let cells = row.cells.iter().map(|c| (c.left, c.right));
        let mut joints = Vec::new();
        borders::walk(grid, inset, pairs, cells, Report, |k, state, from, to| {
            if state != 0 {
                let logical = range.start + 3 + k * 2;
                let idx = body
                    .bases
                    .partition_point(|&(base, _)| base <= logical)
                    .checked_sub(1)?;
                let (base, physical) = body.bases[idx];
                joints.push(Joint {
                    source: physical + (logical - base),
                    state,
                    x: at(from),
                    right: at(to),
                });
            }
            Some(())
        })?;
        Some(Self {
            top: hundredth_millimeters_to_css_px(placed.top),
            bottom: hundredth_millimeters_to_css_px(placed.bottom),
            joints,
        })
    }
}
