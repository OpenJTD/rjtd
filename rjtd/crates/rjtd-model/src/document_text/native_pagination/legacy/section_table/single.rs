//! A one-page applied section can have a different line pitch for each
//! paragraph or cell row. These estimates must sum to the saved reset top.
use super::*;
use rjtd_core::document_text::{DocumentTextStyleResolver, DocumentTextStyleTypedValue::*};

pub(super) struct Rhythm {
    gap: u16,
    end: u32,
}

impl Rhythm {
    pub(super) fn read(
        mark: &[u8],
        marks: &[PageMarkRecordHeader],
        rows: usize,
        font: u16,
        style: &[u8],
    ) -> Option<Self> {
        let [a, b, c] = marks else { return None };
        let [0xc3, 1, hi, lo, 1, 0, _, 0x40, 0, 0] = style else {
            return None;
        };
        let gap = u16::from_be_bytes([*hi, *lo]);
        if (a.offset, a.index, a.flags, a.line_start) != (12, 0, 0x50100, 0)
            || (b.offset, b.index, b.flags) != (96, 1, 0x10000)
            || (c.offset, c.index, c.flags) != (180, 2, 0x10000)
            || a.line_end.checked_add(1)? as usize != rows
            || b.line_start as usize != rows
            || gap == 0
            || gap > font
        {
            return None;
        }
        for offset in [a.offset + 26, a.offset + 60] {
            if read_be16_at(mark, offset)? != font
                || read_be16_at(mark, offset + 2)? != gap
                || read_be16_at(mark, offset + 12)? != font
                || read_be16_at(mark, offset + 16)? != font.checked_add(gap)?
            {
                return None;
            }
        }
        let pitch = read_be16_at(mark, b.offset + 20)?;
        if read_be16_at(mark, b.offset + 34)? != pitch
            || read_be16_at(mark, b.offset + 36)? != pitch
        {
            return None;
        }
        Some(Self {
            gap,
            end: read_be32_at(mark, a.offset + 50)?,
        })
    }

    pub(super) fn project(
        &self,
        doc: &Document,
        sheet: &Sheet,
        rows: &[Row],
    ) -> Option<RecordedPages> {
        let flow = doc.document_text_flow()?;
        let resolver = document_text_style_resolver(doc)?;
        let runs = native_page_source_runs(doc)?;
        let mut runs = runs.iter();
        let mut page = Vec::new();
        let mut grid = None;
        let mut cells = Some(SectionCells::default());
        let mut y = 0;
        for row in rows {
            if row.flag_word != 2 {
                return None;
            }
            let (header, rest) = events(flow, *row)?.split_first()?;
            let info = Properties::read(header, grid)?;
            let data_grid = grid;
            let mut font = None;
            let start = page.len();
            let mut emit = |event: &DocumentTextFlowEvent, slot| {
                if let Some(em) = size(&resolver, event)?
                    && font.replace(em).is_some_and(|prev| prev != em)
                {
                    return None;
                }
                place(&mut page, &mut runs, event, slot)
            };
            if let Some(fields) = info.fields {
                let lead = grid.replace(fields[0]).is_none();
                grid_row(rest, fields, lead, |e, a, b| {
                    emit(e, sheet.slot(0, y, fields[0], a, b)?)
                })?;
            } else {
                let [text] = rest else { return None };
                if !text.text().ends_with('\n') {
                    return None;
                }
                emit(
                    text,
                    RecordedSlot {
                        x: sheet.left,
                        top: sheet.top + y,
                        width: sheet.body_width,
                        font: sheet.font,
                        kind: SlotKind::SectionRow,
                        advance: None,
                    },
                )?;
            }
            let (step, inset) = if let Some(em) = font {
                self.step(sheet.font, em, info.ratio)?
            } else if info.ratio == 1000 && grid.is_none() {
                (sheet.pitch, 0)
            } else {
                return None;
            };
            if let (Some(fields), Some(c)) = (info.fields, cells.as_mut())
                && let Ok(height) = u16::try_from(step)
                && header.table_row_header_fields(if data_grid.is_some() { 5 } else { 15 })
                    == Some(fields)
            {
                c.strokes.push(borders::RuleRow {
                    page: 1,
                    start: row.unit_start,
                    end: row.unit_end,
                    left: sheet.left,
                    width: sheet.body_width,
                    top: sheet.top.checked_add(y)?,
                    height,
                });
            }
            if let Some(extent) = data_grid {
                cells = cells.and_then(|c| c.row(sheet, rest, extent, y, step));
            }
            y = y.checked_add(step)?;
            if y > sheet.body_height {
                return None;
            }
            for part in &mut page[start..] {
                part.slot.font = font?;
                part.slot.kind = SlotKind::SectionRow;
                part.slot.top += inset;
            }
        }
        if runs.next().is_some() || page.is_empty() || y != self.end {
            return None;
        }
        Some(RecordedPages {
            boxes: None,
            pictures: RecordedPictures::default(),
            figures: Default::default(),
            rules: cells.and_then(|c| c.finish(0)),
            layout: sheet.layout,
            pages: vec![page],
        })
    }

    // The applied style's gap agrees with both PageMark endpoints. One
    // half contributes to the natural pitch; scale after truncating it.
    fn step(&self, base: u16, em: u16, ratio: u16) -> Option<(u32, u32)> {
        let gap = (u32::from(em) * u32::from(self.gap)).checked_div(u32::from(base))? / 2;
        let step = (u32::from(em) + gap) * u32::from(ratio) / 1000;
        Some((step, gap * u32::from(ratio.checked_sub(1000)?) / 1000))
    }
}

fn size(
    resolver: &DocumentTextStyleResolver,
    event: &DocumentTextFlowEvent,
) -> Option<Option<u16>> {
    let text = event.text().strip_suffix('\n').unwrap_or(event.text());
    if text.is_empty() {
        return Some(None);
    }
    let start = event.unit_start();
    let end = start + text.encode_utf16().count();
    let value = |key| resolver.uniform_optional_value_in_range(start, end, key);
    for key in [4, 5] {
        if !matches!(value(key)?, None | Some(U8(0 | 100))) {
            return None;
        }
    }
    let Some(U16(size @ 1..=0xfffc)) = value(2)? else {
        return None;
    };
    Some(Some(size))
}

struct Properties<'a> {
    ratio: u16,
    fields: Option<&'a [u16]>,
}

impl<'a> Properties<'a> {
    fn read(header: &'a DocumentTextFlowEvent, grid: Option<u16>) -> Option<Self> {
        let w = header.verified_row_words()?;
        let mut items = w.get(4..w.len().checked_sub(6)?)?;
        let cells = if let [2, 3, 0, n, 0, tail @ ..] = items {
            items = tail;
            Some(n.checked_mul(2)?)
        } else {
            None
        };
        if grid.is_none() {
            items = items.strip_prefix(&[0x17, 1, 0])?;
        }
        let ratio = if let [0x20, 4, 9, a @ 1000..=2000, 9, b, tail @ ..] = items {
            if a != b {
                return None;
            }
            items = tail;
            *a
        } else {
            1000
        };
        if grid.is_none() {
            items = items.strip_prefix(&[0x26, 5, 1, 0, 0, 0, 0])?;
        }
        let fields = if let Some(extent) = cells {
            let values = header.table_row_header_fields(w.len() - items.len() - 10)?;
            if values[..3] != [extent, 0, 0] || grid.is_some_and(|n| n != extent) {
                return None;
            }
            Some(values)
        } else if grid.is_none() && items.is_empty() {
            None
        } else {
            return None;
        };
        Some(Self { ratio, fields })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_paragraph_ratio_after_the_natural_line_step() {
        let rhythm = Rhythm { gap: 111, end: 0 };
        assert_eq!(rhythm.step(370, 370, 1000), Some((425, 0)));
        assert_eq!(rhythm.step(370, 370, 1500), Some((637, 27)));
        assert_eq!(rhythm.step(370, 494, 1000), Some((568, 0)));
        assert!(rhythm.step(0, 370, 1000).is_none());
        assert!(rhythm.step(370, 370, 999).is_none());
    }
}
