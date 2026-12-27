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

            slice.slot.font = u32::from(slice.slot.font).min(available) as u16;
            // Mixed sizes on a common source baseline keep their own
            // advances and vertical sizes, including leading full spaces.
            slice.slot.top = sheet.top
                + top
                + self
                    .height
                    .min(available)
                    .saturating_sub(u32::from(slice.slot.font));
            page.push(slice);
        }
        Some(())
    }
}

impl Row {
    fn slot(&self, sheet: &Sheet, cell: usize, kind: SlotKind, font: u16) -> Option<RecordedSlot> {
        let (left, right) = if let Some(grid) = self.grid {
            let c = self.cells.get(cell.checked_sub(1)?)?;
            let at = |n| sheet.body_width * u32::from(n) / u32::from(grid);
            (at(c.left), at(c.right))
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

    fn indent_at(&self, first: bool) -> u32 {
        if self.grid.is_some() {
            0
        } else if first {
            u32::from(self.indent.first_mm100)
        } else {
            u32::from(self.indent.continuing_mm100)
        }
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
    fn metrics(&self, at: usize, next: usize) -> Option<(u16, u64)> {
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
        let advance = u64::from(em) * u64::from(scale(4)?);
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
        let first_line = range.start == row.start;
        let limit = |first| {
            Some(
                u64::from(self.sheet.body_width.checked_sub(row.indent_at(first))?) * 200
                    + u64::from(self.sheet.font) * 100,
            )
        };
        let mut widths = Vec::<Width>::new();
        let mut lines = Vec::new();
        let mut line = Line::default();
        let mut line_start = range.start;
        let mut used = 0u64;
        let first = self.runs.partition_point(|r| r.end <= range.start);
        for run in self.runs[first..]
            .iter()
            .take_while(|r| r.start < range.end)
        {
            let cell = row.cells.partition_point(|c| c.start <= run.start);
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
                let (font, em) = self.metrics(physical, physical + c.len_utf16())?;
                let columns = display_column_width(c) as u64;
                let advance = em * columns;
                let offset = run.offset + i;
                let new_paragraph = widths.last().is_some_and(|w| w.cell == cell)
                    && line.slices.last()?.paragraph != run.paragraph;
                if new_paragraph
                    || (wrap && used > 0 && used + advance > limit(first_line && lines.is_empty())?)
                {
                    fit(&mut line, &widths, row, line_start..at)?;
                    line_start = at;
                    lines.push(std::mem::take(&mut line));
                    widths.clear();
                    used = 0;
                }
                if let Some(w) = widths.last_mut()
                    && w.cell == cell
                    && w.em == em
                    && line.slices.last()?.slot.font == font
                {
                    let slice = line.slices.last_mut()?;
                    if offset != slice.end {
                        return None;
                    }
                    slice.end += 1;
                    w.columns += columns;
                    w.ends_space = c.is_whitespace();
                } else {
                    let slot = row.slot(self.sheet, cell, kind, font)?;
                    line.slices.push(Slice {
                        paragraph: run.paragraph,
                        start: offset,
                        end: offset + 1,
                        slot,
                    });
                    widths.push(Width {
                        cell,
                        em,
                        columns,
                        starts_space: c.is_whitespace(),
                        ends_space: c.is_whitespace(),
                    });
                }
                used = used.checked_add(advance)?;
                line.height = line.height.max(u32::from(font));
            }
        }
        fit(&mut line, &widths, row, line_start..range.end)?;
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

struct Width {
    cell: usize,
    em: u64,
    columns: u64,
    starts_space: bool,
    ends_space: bool,
}

// Keep text layout, SVG, PDF and hit testing on the same grid. Advance is
// measured in hundredths of a millimeter per full-width character.
fn fit(line: &mut Line, widths: &[Width], row: &Row, range: Range<usize>) -> Option<()> {
    let first = range.start == row.start;
    let i = row.anchors.partition_point(|&(at, _)| at < range.start);
    line.anchors.extend(
        row.anchors[i..]
            .iter()
            .take_while(|&&(at, _)| at < range.end)
            .map(|&(_, id)| id),
    );

    let mut slices = line.slices.as_mut_slice();
    for group in widths.chunk_by(|a, b| a.cell == b.cell) {
        let (parts, tail) = slices.split_at_mut_checked(group.len())?;
        slices = tail;
        let slot = parts.first()?.slot;
        let inset = row.indent_at(first);
        let room = u64::from(slot.width.checked_sub(inset)?) * 2;
        let nominal = group.iter().map(|w| w.columns * w.em).sum::<u64>();
        if nominal == 0 {
            return None;
        }
        // Rounding one early run up must not consume the last run's space.
        let rounded = group
            .iter()
            .map(|w| w.columns * ((w.em + 50) / 100))
            .sum::<u64>();
        let mut span = 0u64;
        for (s, w) in parts.iter_mut().zip(group) {
            let step = if rounded <= room {
                (w.em + 50) / 100
            } else {
                (w.em * room) / nominal
            };
            if step == 0 {
                return None;
            }
            s.slot.advance = Some(u16::try_from(step).ok()?);
            span += step * w.columns;
        }
        let alignment = if row.grid.is_none() {
            row.align
        } else if group.first()?.starts_space || group.last()?.ends_space {
            0
        } else {
            row.cells.get(group.first()?.cell.checked_sub(1)?)?.align
        };
        let shift = match alignment {
            1 => (room - span) / 2,
            2 => room - span,
            _ => 0,
        };
        let mut at = u32::try_from(shift).ok()?;
        for (s, w) in parts.iter_mut().zip(group) {
            let end = at + u32::try_from(u64::from(s.slot.advance?) * w.columns).ok()?;
            s.slot.x += inset + at / 2;
            s.slot.width = end.div_ceil(2) - at / 2;
            at = end;
        }
    }
    slices.is_empty().then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(font: u16) -> Slice {
        Slice {
            paragraph: 0,
            start: 0,
            end: 1,
            slot: RecordedSlot {
                x: 100,
                top: 0,
                width: 2000,
                font,
                kind: SlotKind::SavedRow,
                advance: None,
            },
        }
    }

    fn width(cell: usize, em: u64) -> Width {
        Width {
            cell,
            em: em * 100,
            columns: 2,
            starts_space: false,
            ends_space: false,
        }
    }

    #[test]
    fn recorded_report_alignment_keeps_mixed_widths_and_source_edges() {
        let mut row = Row::default();
        row.grid = Some(40);
        row.cells.push(rows::Cell {
            start: 0,
            left: 0,
            right: 40,
            align: 2,
        });
        let mut line = Line {
            slices: vec![part(352), part(317)],
            ..Line::default()
        };
        fit(&mut line, &[width(1, 352), width(1, 317)], &row, 0..2).unwrap();
        let a = line.slices[0].slot;
        let b = line.slices[1].slot;
        assert_eq!((a.x, a.width, a.advance), (1431, 352, Some(352)));
        assert_eq!((b.x, b.x + b.width, b.advance), (1783, 2100, Some(317)));
        row.cells[0].align = 1;
        let mut line = Line {
            slices: vec![part(400)],
            ..Line::default()
        };
        fit(&mut line, &[width(1, 400)], &row, 0..1).unwrap();
        assert_eq!(line.slices[0].slot.x, 900);
        let mut line = Line {
            slices: vec![part(400)],
            ..Line::default()
        };
        let mut padded = width(1, 400);
        padded.starts_space = true;
        fit(&mut line, &[padded], &row, 0..1).unwrap();
        assert_eq!(line.slices[0].slot.x, 100);
    }

    #[test]
    fn recorded_report_wrapped_lines_use_their_own_indent_and_anchors() {
        let mut row = Row::default();
        row.indent = native_indent_fields(&[1, 300, 0, 100, 0]).unwrap();
        row.anchors = vec![(4, 1), (7, 2), (15, 3)];
        for (range, x, id) in [(0..7, 200, 1), (7..15, 400, 2)] {
            let mut line = Line {
                slices: vec![part(400)],
                ..Line::default()
            };
            fit(&mut line, &[width(0, 400)], &row, range).unwrap();
            assert_eq!(line.slices[0].slot.x, x);
            assert_eq!(line.anchors, vec![id]);
        }
    }
}
