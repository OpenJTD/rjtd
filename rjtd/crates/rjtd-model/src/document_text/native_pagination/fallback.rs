//! Recover page boundaries independently of row geometry. Only verified
//! uniform pages may override wrapping. Table positions remain separate.
use super::boundaries::{recorded_breaks, row_grid};
use crate::*;

use std::collections::BTreeMap;

pub(super) type Breaks = BTreeMap<usize, Vec<usize>>;

#[derive(Default)]
pub(crate) struct FallbackPlan {
    pub(crate) cuts: Breaks,
    pub(crate) blank_tail: bool,
    grid: RowGrid,
}

// The same character ranges drive preflight, text output and caret offsets.
// Only the output pass needs to materialize the strings.
pub(crate) struct LineSpan {
    pub(crate) chars: std::ops::Range<usize>,
    pub(crate) break_after: bool,
    pub(crate) top: Option<u32>,
}

fn line_spans<'a>(
    para: &'a Paragraph,
    wrap: LineWrap,
    cuts: &'a [usize],
    rows: &'a [GridRow],
) -> impl Iterator<Item = LineSpan> + 'a {
    let mut start = 0;
    let mut remaining = cuts.iter().copied().peekable();
    wrap.grid_chars(para, cuts, rows)
        .map(|(_, soft)| soft)
        .chain(std::iter::once(true))
        .enumerate()
        .filter_map(move |(end, soft)| {
            let break_after = remaining.next_if_eq(&end).is_some();
            if !soft && !break_after {
                return None;
            }
            let chars = start..end;
            let top = rows
                .binary_search_by_key(&start, |r| r.start)
                .ok()
                .map(|i| rows[i])
                .filter(|r| r.end == end)
                .map(|r| r.top);
            start = end;
            Some(LineSpan {
                chars,
                break_after,
                top,
            })
        })
}

impl FallbackPlan {
    pub(crate) fn resolve(doc: &Document, layout: PageLayout, mode: WritingMode) -> Self {
        let explicit = projected_page_breaks(doc);
        if !mode.is_vertical()
            && let Some(plan) = Self::recorded(doc, layout, mode, &explicit)
        {
            return plan;
        }
        Self {
            cuts: explicit,
            ..Self::default()
        }
    }

    fn recorded(
        doc: &Document,
        layout: PageLayout,
        mode: WritingMode,
        explicit: &Breaks,
    ) -> Option<Self> {
        let (cuts, blank_tail) = recorded_breaks(doc, explicit)?;
        let mut plan = Self {
            cuts,
            blank_tail,
            ..Self::default()
        };
        let expected = 1 + plan.cuts.values().map(Vec::len).sum::<usize>();
        let pages = plan.measure(doc, layout, mode).ok()?.pages;
        if pages > expected && expected > 2 {
            plan.reconcile_overflow(doc, layout, mode, explicit, expected)?;
        } else if pages != expected {
            return None;
        } else if let Some(grid) = row_grid(doc, layout, expected)
            && !grid.is_empty()
        {
            plan.grid = grid;
            if !plan
                .measure(doc, layout, mode)
                .is_ok_and(|m| m.pages == expected)
            {
                plan.grid.clear();
            }
        }
        Some(plan)
    }

    pub(crate) fn paragraph<'a>(
        &'a self,
        index: usize,
        para: &'a Paragraph,
        wrap: LineWrap,
        saved: Option<(usize, RecordedSlot)>,
    ) -> (Option<RecordedSlot>, impl Iterator<Item = LineSpan> + 'a) {
        let cuts = self.cuts.get(&index).map(Vec::as_slice).unwrap_or_default();
        let rows = self.grid.get(&index).map(Vec::as_slice).unwrap_or_default();
        let (wrap, slot) = wrap.for_source_line(saved, index, cuts);
        (slot, line_spans(para, wrap, cuts, rows))
    }

    pub(crate) fn measure(
        &self,
        doc: &Document,
        layout: PageLayout,
        mode: WritingMode,
    ) -> Result<PageOutputShape> {
        let wrap = LineWrap::for_document(doc, layout, mode);
        let saved = classic_paragraph(doc, layout, mode);
        let mut check = PagePreflight::new(layout.lines_per_page(mode));
        let mut index = 0;
        for block in doc.blocks() {
            match block {
                Block::Paragraph(para) => {
                    check.push_spans(self.paragraph(index, para, wrap, saved).1)?;
                    index += 1;
                }
                Block::Unknown(_) => {
                    check.push_line(true, false)?;
                    check.push_line(false, true)?;
                }
            }
        }
        if self.blank_tail {
            check.push_line(false, false)?;
        }
        check.finish(!doc.raw_streams().is_empty())
    }

    // Reflow can cross a saved boundary before the paragraph ends. In that
    // case do not eject a second page for the same soft boundary. Require a
    // separate anchor and check the resulting layout again with the normal wrap.
    fn reconcile_overflow(
        &mut self,
        doc: &Document,
        layout: PageLayout,
        mode: WritingMode,
        explicit: &Breaks,
        expected: usize,
    ) -> Option<()> {
        let wrap = LineWrap::for_document(doc, layout, mode);
        let saved = classic_paragraph(doc, layout, mode);
        let mut check = PagePreflight::new(layout.lines_per_page(mode));
        let mut ordinal = 0;
        let mut skipped = false;
        for (index, block) in doc.blocks().iter().enumerate() {
            let Block::Paragraph(para) = block else {
                return None;
            };
            let Some(offsets) = self.cuts.get(&index) else {
                let (line, _) = wrap.for_source_line(saved, index, &[]);
                check.push_spans(line_spans(para, line, &[], &[])).ok()?;
                continue;
            };
            ordinal += 1;
            if offsets.len() != 1 {
                return None;
            }
            let mut trial = check;
            trial
                .push_spans(line_spans(para, wrap, offsets, &[]))
                .ok()?;
            if trial.shape.pages == ordinal {
                check = trial;
                continue;
            }
            if trial.shape.pages != ordinal + 1
                || explicit.contains_key(&index)
                || explicit
                    .get(&(index + 1))
                    .is_some_and(|v| v.first() == Some(&0))
                || (ordinal + 1 == expected && self.blank_tail)
                || saved.is_some_and(|(i, _)| i == index)
            {
                return None;
            }
            check.push_spans(line_spans(para, wrap, &[], &[])).ok()?;
            if check.shape.pages != ordinal {
                return None;
            }
            self.cuts.remove(&index);
            skipped = true;
        }
        (skipped
            && !self.cuts.is_empty()
            && self.measure(doc, layout, mode).ok()?.pages == expected)
            .then_some(())
    }
}
impl PagePreflight {
    fn push_spans(&mut self, spans: impl Iterator<Item = LineSpan>) -> Result<()> {
        for span in spans {
            self.push_line(!span.chars.is_empty(), false)?;
            if span.break_after {
                self.force_page_break()?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct GridRow {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) top: u32,
}
pub(super) type RowGrid = BTreeMap<usize, Vec<GridRow>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_and_output_share_scalar_ranges_including_empty_cuts() {
        let p = Paragraph::from_text("A😀BC");
        let rows = [
            GridRow {
                start: 0,
                end: 2,
                top: 0,
            },
            GridRow {
                start: 2,
                end: 4,
                top: 500,
            },
        ];
        let layout = || line_spans(&p, LineWrap::grid(2), &[0, 2, 4], &rows);
        let actual = layout()
            .map(|s| (s.chars, s.break_after, s.top))
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            [
                (0..0, true, None),
                (0..2, true, Some(0)),
                (2..4, true, Some(500))
            ]
        );
        let mut preflight = PagePreflight::new(4);
        preflight.push_spans(layout()).unwrap();
        let shape = preflight.finish(false).unwrap();
        assert_eq!((shape.pages, shape.lines), (2, 2));
    }
}
