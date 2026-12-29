//! Landscape vertical manuscript grids. The two panel starts on a sheet
//! have the same page index. A reset can invalidate the final panel's
//! range without invalidating the column records preceding it.
use crate::document_text_text_style::document_view_style_payload;
use crate::{
    Document, page_margins_mm100_at, page_size_mm100_from_encoded_shift8, raw_stream_bytes,
    read_be16_at, read_be32_at,
};
use rjtd_core::document_text::RewrittenDocumentText;
use rjtd_core::layout_mark::line_mark::{
    BASE_UNIT, HEADER_BYTES, LineMarkDeltas, LineMarkInterval as Row, RECORD_BYTES,
};
use rjtd_core::{Error, Result};

pub(super) const PARAGRAPH: [u16; 10] = [28, 16, 10, 0, 65535, 0, 10, 0, 16, 31];
pub(super) const STYLED_PARAGRAPH: [u16; 14] =
    [28, 16, 14, 0, 0x50, 2, 1, 65533, 65535, 0, 14, 0, 16, 31];

pub(super) struct Grid {
    pub(super) size: (u32, u32),
    pub(super) edges: [u16; 4],
    pub(super) gutter: u32,
    pub(super) columns: usize,
    pub(super) half_cells: usize,
    pub(super) pitch: u32,
    pub(super) font: u16,
}

impl Grid {
    // The observed wrap can use one extra cell. The exact punctuation
    // rule is unknown. A smaller pitch must still fit the saved type size.
    pub(super) fn cell_height(&self, units: usize) -> Option<u16> {
        if units > self.half_cells + 2 {
            return None;
        }
        let height = u16::try_from(2 * self.height()? / units.max(self.half_cells) as u32).ok()?;
        (height >= self.font).then_some(height)
    }

    pub(super) fn panel_width(&self) -> Option<u32> {
        let [left, right, _, _] = self.edges.map(u32::from);
        Some(self.size.0.checked_sub(left + right + self.gutter)? / 2)
    }

    pub(super) fn height(&self) -> Option<u32> {
        let [_, _, top, bottom] = self.edges.map(u32::from);
        self.size.1.checked_sub(top + bottom)
    }

    pub(super) fn read(doc: &Document) -> Option<Self> {
        let line = raw_stream_bytes(doc, "/LineMark")?;
        if read_be16_at(line, 0)? != 0x0909 {
            return None;
        }
        let view = document_view_style_payload(doc, 0x1001)?;
        let margins = document_view_style_payload(doc, 0x1002)?;
        let [0xc2, _, _, 1, hi, lo, 0x40, 0, 4, 0, 0, 0, 8] =
            document_view_style_payload(doc, 0x100b)?
        else {
            return None;
        };
        let half_cells = usize::from(u16::from_be_bytes([*hi, *lo]));
        let [2, a, b] = document_view_style_payload(doc, 0x100d)? else {
            return None;
        };
        let columns = usize::from(u16::from_be_bytes([*a, *b]));
        if view.len() != 269
            || view[..4] != [15, 0, 11, 0]
            || margins.len() != 36
            || margins[..2] != [0, 0xf8]
            || margins[12..15] != [0x52, 1, 1]
            || !(2..=256).contains(&columns)
            || !(4..=512).contains(&half_cells)
            || !half_cells.is_multiple_of(2)
            || read_be32_at(line, 10)? as usize != columns
        {
            return None;
        }
        let size =
            page_size_mm100_from_encoded_shift8(read_be32_at(view, 4)?, read_be32_at(view, 8)?)?;
        let edges = page_margins_mm100_at(margins, 2)?;
        let gutter = u32::from(read_be16_at(margins, 10)?);
        let pm = raw_stream_bytes(doc, "/PageMark")?;
        let pitch = u32::from(read_be16_at(pm, 54)?);
        let font = doc.default_font_size_mm100_candidate()?;
        let grid = Self {
            size,
            edges,
            gutter,
            columns,
            half_cells,
            pitch,
            font,
        };
        if size.0 <= size.1
            || font == 0
            || pitch != u32::from(font) + u32::from(read_be16_at(pm, 40)?)
            || read_be16_at(pm, 50)? != font
            || grid.panel_width()?.abs_diff(pitch * columns as u32) > columns as u32
            || grid.height()? * 2 < u32::from(font) * grid.half_cells as u32
            || read_be32_at(raw_stream_bytes(doc, "/PaperMark")?, 16)? != 0x20010
        {
            return None;
        }
        Some(grid)
    }

    pub(super) fn rows(&self, doc: &Document, line: &[u8], data: &[u8]) -> Option<Vec<Row>> {
        let end = BASE_UNIT.checked_add(read_be32_at(data, 28)? as usize)?;
        let mut rows: Vec<_> = LineMarkDeltas::new(line).intervals().collect();
        if !line.starts_with(&[9, 9, 0, 0, 0, 1, 0, 0])
            || !data.starts_with(b"SsmgV.01")
            || data.get(20..28)? != b"TextV.01"
            || end > data.len() / 2
            || read_be32_at(line, 14)? as usize != rows.len().checked_sub(1)?
            || rows.last()?.unit_end >= end
        {
            return None;
        }
        validate_panels(doc, self, &rows)?;
        recover_last_panel(line, data, end, &mut rows, self.columns)?;
        Some(rows)
    }
}

// The first entry after the reset gives the absolute end of two columns.
// Only one complete paragraph break can disambiguate that lost boundary.
fn recover_last_panel(
    line: &[u8],
    data: &[u8],
    end: usize,
    rows: &mut Vec<Row>,
    limit: usize,
) -> Option<()> {
    let view = LineMarkDeltas::new(line);
    let prefix = rows.len();
    let (reset, 1) = view.record(prefix)? else {
        return None;
    };
    let (absolute, 2) = view.record(prefix + 1)? else {
        return None;
    };
    let stop = view.capacity().checked_sub(1)?;
    let from = rows.last()?.unit_end;
    if view.complete_count()? != prefix + 2
        || line.len() != HEADER_BYTES + (stop + 1) * RECORD_BYTES
        || !(3..=limit).contains(&stop.checked_sub(prefix)?)
        || reset >= 0
        || usize::from(reset.unsigned_abs()) != from.checked_sub(BASE_UNIT)? + 1
        || absolute <= 0
        || from >= end
    {
        return None;
    }
    let mut at = BASE_UNIT + absolute as usize - 1;
    if at <= from || at > end {
        return None;
    }
    let pair = data.get(from * 2..at * 2)?.as_chunks::<2>().0;
    let sep = pair.iter().position(|b| *b == [0, 10])?;
    let mid = from + sep + 1;
    if sep == 0
        || at <= mid + PARAGRAPH.len()
        || !pair[sep + 1..].starts_with(&PARAGRAPH.map(u16::to_be_bytes))
        || pair[..sep]
            .iter()
            .chain(&pair[sep + 1 + PARAGRAPH.len()..])
            .any(|b| u16::from_be_bytes(*b) < 32)
    {
        return None;
    }
    rows.push(Row {
        record_index: prefix,
        unit_start: from,
        unit_end: mid,
        flag_word: 1,
    });
    rows.push(Row {
        record_index: prefix + 1,
        unit_start: mid,
        unit_end: at,
        flag_word: 2,
    });
    for i in prefix + 2..=stop {
        let b = HEADER_BYTES + i * RECORD_BYTES;
        let delta = read_be16_at(line, b)? as i16;
        let flag = read_be16_at(line, b + 2)?;
        if i == stop {
            if at != end + 1
                || delta >= 0
                || usize::from(delta.unsigned_abs()) != at - BASE_UNIT + 1
                || flag != 2
            {
                return None;
            }
        } else {
            if delta <= 0 || !matches!(flag, 0 | 2) {
                return None;
            }
            let to = at.checked_add(delta as usize)?;
            if to > end + 1 {
                return None;
            }
            rows.push(Row {
                record_index: i,
                unit_start: at,
                unit_end: to,
                flag_word: flag,
            });
            at = to;
        }
    }
    Some(())
}

fn validate_panels(doc: &Document, grid: &Grid, rows: &[Row]) -> Option<()> {
    let [page] = doc.page_marks() else {
        return None;
    };
    let marks = raw_stream_bytes(doc, "/PageMark")?;
    let paper = raw_stream_bytes(doc, "/PaperMark")?;
    let full = rows.len() / grid.columns;
    let count = full + 2;
    if full == 0
        || count / 2 > 256
        || rows.len() + 2 >= 10_000
        || !full.is_multiple_of(2)
        || full * grid.columns != rows.len()
        || page.source_stream() != "/PageMark"
        || page.family() != "fixed84"
        || page.entries().len() != count
        || marks.len() != 12 + 84 * count
        || read_be32_at(marks, 0)? as usize != count
        || read_be32_at(marks, 8)? as usize != full
        || read_be32_at(paper, 0)? as usize != count / 2
        || read_be32_at(paper, 4)? != 12
        || read_be32_at(paper, 8)? as usize != count / 2 - 1
        || paper.len() != 12 + 8 * (count / 2 + 1)
    {
        return None;
    }
    for (j, m) in page.entries().iter().enumerate() {
        let at = 12 + j * 84;
        let first = j * grid.columns;
        if m.index()? as usize != j / 2
            || m.flags()? != if j % 2 == 0 { 0x10000 } else { 0x30000 }
            || (j % 2 == 0
                && (read_be32_at(paper, 12 + 4 * j)? as usize != j
                    || read_be32_at(paper, 16 + 4 * j)? != if j == 0 { 0x20010 } else { 0x20000 }))
        {
            return None;
        }
        if j < full {
            if m.line_start()? as usize != first
                || m.line_end()? as usize != first + grid.columns - 1
                || read_be16_at(marks, at + 38)? != grid.font
                || u32::from(read_be16_at(marks, at + 42)?) != grid.pitch
                || read_be32_at(marks, at + 50)? != grid.pitch * (grid.columns - 1) as u32
                || rows[first..first + grid.columns]
                    .iter()
                    .enumerate()
                    .any(|(i, r)| (r.flag_word & 1 != 0) != (i == 0))
            {
                return None;
            }
        } else {
            let expected = rows.len() + 2 * (j - full);
            if m.line_start()? as usize != expected
                || m.line_end()? as usize != rows.len() + 1 + (j - full)
                || read_be32_at(marks, at + 50)? != 0
            {
                return None;
            }
        }
    }
    (read_be32_at(paper, 12 + 4 * count)? as usize == count
        && read_be32_at(paper, 16 + 4 * count)? == 0x20000)
        .then_some(())
}

// The generic legacy writer deliberately stops at the declared count. Only
// the complete paired grid identifies the extra rows as live columns and
// proves that the final word is a second reset, not unused capacity.
pub(crate) fn rebase_manuscript_tail(
    doc: &Document,
    data: &[u8],
    edit: &RewrittenDocumentText,
    line: &[u8],
    updated: &mut [u8],
) -> Result<()> {
    if edit.old_units() == edit.new_units() || !line.starts_with(&[9, 9]) {
        return Ok(());
    }
    let Some(grid) = Grid::read(doc) else {
        return Ok(());
    };
    let Some(rows) = grid.rows(doc, line, data) else {
        return Ok(());
    };
    let unsupported = || Error::Unsupported("edit changes unverified manuscript columns");
    let prefix = LineMarkDeltas::new(line)
        .complete_count()
        .and_then(|n| n.checked_sub(2))
        .ok_or_else(unsupported)?;
    let from = rows.get(prefix).ok_or_else(unsupported)?.unit_start;
    let before = BASE_UNIT + edit.old_units();
    let after = BASE_UNIT + edit.new_units();
    let shifted = BASE_UNIT + edit.rebase_unit_offset(from - BASE_UNIT)?;
    // All length changes must precede the reset. Do not relocate an inferred
    // paragraph break or try to reflow the recovered panel.
    let tail = HEADER_BYTES + (prefix + 2) * RECORD_BYTES;
    if line.get(tail..) != updated.get(tail..)
        || rows.last().is_none_or(|r| r.unit_end != before + 1)
        || data.get(from * 2..before * 2).ok_or_else(unsupported)?
            != edit
                .bytes()
                .get(shifted * 2..after * 2)
                .ok_or_else(unsupported)?
    {
        return Err(unsupported());
    }
    let end = line.len() - RECORD_BYTES;
    let reset = i16::try_from(-(edit.new_units() as i64 + 2)).map_err(|_| unsupported())?;
    updated[end..end + 2].copy_from_slice(&reset.to_be_bytes());
    let next = grid
        .rows(doc, updated, edit.bytes())
        .ok_or_else(unsupported)?;
    if next.len() != rows.len()
        || next.get(prefix).is_none_or(|r| r.unit_start != shifted)
        || next.last().is_none_or(|r| r.unit_end != after + 1)
        || !rows.iter().zip(&next).all(|(old, new)| {
            let Some(shape) = grid.column_shape(data, old, before) else {
                return false;
            };
            Some(shape) == grid.column_shape(edit.bytes(), new, after)
        })
    {
        return Err(unsupported());
    }
    Ok(())
}

impl Grid {
    // Compare the stored header and break for each column independently of
    // the edited literal. An overfull column would require a separate reflow.
    fn column_shape<'a>(
        &self,
        data: &'a [u8],
        row: &Row,
        end: usize,
    ) -> Option<(&'a [[u8; 2]], bool)> {
        if row.flag_word > 3 {
            return None;
        }
        let words = data
            .get(row.unit_start * 2..row.unit_end.min(end) * 2)?
            .as_chunks::<2>()
            .0;
        let header = if row.flag_word & 2 == 0 {
            0
        } else if words.starts_with(&PARAGRAPH.map(u16::to_be_bytes)) {
            PARAGRAPH.len()
        } else if words.starts_with(&STYLED_PARAGRAPH.map(u16::to_be_bytes)) {
            STYLED_PARAGRAPH.len()
        } else {
            return None;
        };
        let (marker, body) = words.split_at(header);
        let text = body.strip_suffix(&[[0, 10]]).unwrap_or(body);
        if text.is_empty() && !(row.unit_end == end + 1 && row.delta() == 11) {
            return None;
        }
        let mut cells = 0;
        for c in char::decode_utf16(text.iter().copied().map(u16::from_be_bytes)) {
            let c = c.ok()?;
            if c.is_control() {
                return None;
            }
            cells += if c.is_ascii() { 1 } else { 2 };
        }
        self.cell_height(cells)?;
        Some((marker, body.len() != text.len()))
    }
}

#[cfg(test)]
mod tests;
