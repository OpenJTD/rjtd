//! Keep whole table rows together. A saved line can split an ordinary
//! paragraph. Only text after the last saved line is wrapped by width.
use super::*;
use rjtd_core::document_text::DocumentTextStyleTypedValue::{U8, U16};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Line {
    pub(super) slices: Vec<Slice>,
    anchors: Vec<u16>,
    grid_row: Option<usize>,
    pub(super) pitch: u32,
    pub(super) height: u32,
}

impl Line {
    pub(super) fn place(
        self,
        page: &mut Vec<Slice>,
        sheet: &Sheet,
        top: u32,
        step: u32,
        number: usize,
        placed: &mut Placement,
    ) -> Option<()> {
        let available = sheet.body_height.checked_sub(top)?.min(step);
        if let Some(start) = self.grid_row {
            placed.record(start, number, sheet.top + top, available)?;
        }
        placed
            .anchors
            .extend(self.anchors.into_iter().map(|id| FrameAnchor {
                parent: None,
                id,
                page: number,
                x: sheet.left,
                y: sheet.top + top,
            }));
        for mut slice in self.slices {
            if available == 0 {
                return None;
            }
            slice.slot.top = sheet.top + top;
            slice.slot.font = u32::from(slice.slot.font).min(available) as u16;
            page.push(slice);
        }
        Some(())
    }
}

impl Row {
    fn slot(&self, sheet: &Sheet, cell: usize, kind: SlotKind, font: u16) -> Option<RecordedSlot> {
        let (left, right) = if let Some(grid) = self.grid {
            let &(_, left, right) = self.cells.get(cell.checked_sub(1)?)?;
            let at = |n| sheet.body_width * u32::from(n) / u32::from(grid);
            (at(left), at(right))
        } else {
            (0, sheet.body_width)
        };
        (right > left).then_some(RecordedSlot {
            x: sheet.left + left,
            top: 0,
            width: right - left,
            font,
            kind,
            advance: None,
        })
    }

    fn line_pitch(&self, sheet: &Sheet, height: u32) -> Option<u32> {
        let pitch = match self.pitch {
            Some((8, n)) => u32::from(n),
            Some((9, n)) => height.checked_mul(u32::from(n))?.checked_add(500)? / 1000,
            _ => sheet.pitch,
        };
        (pitch > 0 && pitch <= sheet.body_height).then_some(pitch)
    }
}

pub(super) struct Typesetter<'a> {
    pub(super) sheet: &'a Sheet,
    pub(super) runs: &'a [rows::Run<'a>],
    pub(super) resolver: DocumentTextStyleResolver,
}

impl Typesetter<'_> {
    fn metrics(&self, at: usize, next: usize, c: char) -> Option<(u16, u64)> {
        let get = |k| self.resolver.uniform_optional_value_in_range(at, next, k);
        let em = match get(2)? {
            None | Some(U16(0)) => self.sheet.font,
            Some(U16(n @ 1..=0xfffc)) => n,
            _ => return None,
        };
        let scale = |k| match get(k)? {
            None | Some(U8(0)) => Some(100),
            Some(U8(n)) => Some(u32::from(n)),
            _ => None,
        };
        let h = u16::try_from((u32::from(em) * scale(5)? + 50) / 100).ok()?;
        let advance = u64::from(em) * u64::from(scale(4)?) * display_column_width(c) as u64;
        (h > 0 && u32::from(h) <= self.sheet.body_height).then_some((h, advance))
    }

    pub(super) fn lines(
        &self,
        row: &Row,
        range: Range<usize>,
        kind: SlotKind,
    ) -> Option<Vec<Line>> {
        if range.start < row.start
            || range.end > row.end
            || range.is_empty()
            || (row.grid.is_some() && range != (row.start..row.end))
        {
            return None;
        }
        let wrap = kind == SlotKind::ReflowedRow && row.grid.is_none();
        // Saved ordinary lines can exceed the printable width by a
        // fraction of a cell. Allow half an em for justification. The
        // final placement still fits the actual body width.
        let limit = u64::from(self.sheet.body_width) * 200 + u64::from(self.sheet.font) * 100;
        let mut lines = Vec::new();
        let mut line = Line::default();
        let mut last = None;
        let mut used = 0u64;
        let first = self.runs.partition_point(|r| r.end <= range.start);
        for run in self.runs[first..]
            .iter()
            .take_while(|r| r.start < range.end)
        {
            let cell = row.cells.partition_point(|&(at, _, _)| at <= run.start);
            let from = range.start.max(run.start);
            let to = range.end.min(run.end);
            let mut pos = run.start;
            for (i, c) in run.text.chars().enumerate() {
                let at = pos;
                pos += c.len_utf16();
                if pos <= from {
                    continue;
                }
                if at >= to {
                    break;
                }
                if at < from || pos > to {
                    return None;
                }
                let physical = run.physical + (at - run.start);
                let (font, advance) = self.metrics(physical, physical + c.len_utf16(), c)?;
                let offset = run.offset + i;
                let new_paragraph =
                    last == Some(cell) && line.slices.last()?.paragraph != run.paragraph;
                if new_paragraph || (wrap && used > 0 && used + advance > limit) {
                    lines.push(std::mem::take(&mut line));
                    last = None;
                    used = 0;
                }
                if last == Some(cell) {
                    let slice = line.slices.last_mut()?;
                    if offset != slice.end {
                        return None;
                    }
                    slice.end += 1;
                    slice.slot.font = slice.slot.font.max(font);
                } else {
                    let slot = row.slot(self.sheet, cell, kind, font)?;
                    line.slices.push(Slice {
                        paragraph: run.paragraph,
                        start: offset,
                        end: offset + 1,
                        slot,
                    });
                    last = Some(cell);
                }
                used = used.checked_add(advance)?;
                line.height = line.height.max(u32::from(font));
            }
        }
        if lines.is_empty()
            && row.grid.is_none()
            && row.align != 0
            && let [s] = line.slices.as_mut_slice()
        {
            let width = u32::try_from(used.div_ceil(200)).ok()?;
            let shift = s.slot.width.saturating_sub(width) * u32::from(row.align) / 2;
            s.slot.x += shift;
            s.slot.width -= shift;
        }
        if lines.is_empty() {
            line.anchors.extend(
                row.anchors
                    .iter()
                    .filter_map(|&(at, id)| range.contains(&at).then_some(id)),
            );
        }
        lines.push(line);
        let height = lines.iter().map(|l| l.height).max()?.max(1);
        for line in &mut lines {
            line.grid_row = row.grid.map(|_| row.start);
            if line.slices.is_empty() {
                line.height = u32::from(self.sheet.font);
            }
            line.pitch = if row.section.is_some() {
                0
            } else {
                row.line_pitch(self.sheet, height.max(line.height))?
            };
        }
        Some(lines)
    }
}
