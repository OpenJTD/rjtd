//! Landscape vertical manuscript grids. The two panel starts on a sheet
//! have the same page index. A reset can invalidate the final panel's
//! range without invalidating the column records preceding it.
use super::*;
use rjtd_core::layout_mark::line_mark::{HEADER_BYTES, RECORD_BYTES};

type Row = ShanaiLanLineMarkInterval;

struct Grid {
    layout: PageLayout,
    right: u32,
    top: u32,
    height: u32,
    panel_step: u32,
    columns: usize,
    half_cells: usize,
    pitch: u32,
    font: u16,
}

impl Grid {
    fn read(doc: &Document) -> Option<Self> {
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
            || usize::from(read_be16_at(line, 12)?) != columns
        {
            return None;
        }
        let size =
            page_size_mm100_from_encoded_shift8(read_be32_at(view, 4)?, read_be32_at(view, 8)?)?;
        let edges = page_margins_mm100_at(margins, 2)?;
        let [left, right, top, bottom] = edges.map(u32::from);
        let gutter = u32::from(read_be16_at(margins, 10)?);
        let panel = size.0.checked_sub(left + right + gutter)? / 2;
        let height = size.1.checked_sub(top + bottom)?;
        let pm = raw_stream_bytes(doc, "/PageMark")?;
        let pitch = u32::from(read_be16_at(pm, 54)?);
        let font = doc.default_font_size_mm100_candidate()?;
        if size.0 <= size.1
            || font == 0
            || pitch != u32::from(font) + u32::from(read_be16_at(pm, 40)?)
            || read_be16_at(pm, 50)? != font
            || panel.abs_diff(pitch * columns as u32) > columns as u32
            || height * 2 < u32::from(font) * half_cells as u32
            || read_be32_at(raw_stream_bytes(doc, "/PaperMark")?, 16)? != 0x20010
        {
            return None;
        }
        let mut layout = page_layout_from_size_mm100(size);
        layout.source_margins = Some(edges.map(|n| hundredth_millimeters_to_css_px(u32::from(n))));
        Some(Self {
            layout,
            right: size.0 - right - (pitch - u32::from(font)) / 2,
            top,
            height,
            panel_step: panel + gutter,
            columns,
            half_cells,
            pitch,
            font,
        })
    }
}

impl Document {
    pub(crate) fn manuscript_layout_hint(&self) -> Option<SourceDocumentLayoutHint> {
        let grid = Grid::read(self)?;
        Some(SourceDocumentLayoutHint {
            basis: "vertical-manuscript-grid-candidate",
            fallback_layout: grid.layout,
            writing_mode: WritingMode::VerticalRl,
            override_decoded_layout: true,
            margin_override_px: None,
            vertical_wrap_columns_override: Some(grid.half_cells),
        })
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
        || at <= mid + 10
        || pair[sep + 1..sep + 11]
            != [28u16, 16, 10, 0, 65535, 0, 10, 0, 16, 31].map(u16::to_be_bytes)
        || pair[..sep]
            .iter()
            .chain(&pair[sep + 11..])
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
    let marks = raw_stream_bytes(doc, "/PageMark")?;
    let paper = raw_stream_bytes(doc, "/PaperMark")?;
    let full = rows.len() / grid.columns;
    let count = full + 2;
    if full == 0
        || !full.is_multiple_of(2)
        || full * grid.columns != rows.len()
        || marks.len() != 12 + 84 * count
        || read_be32_at(marks, 0)? as usize != count
        || read_be32_at(marks, 8)? as usize != full
        || read_be32_at(paper, 0)? as usize != count / 2
        || paper.len() != 12 + 8 * (count / 2 + 1)
    {
        return None;
    }
    for j in 0..count {
        let at = 12 + j * 84;
        let m = page_mark_record_header_at(marks, at, &[1, 3])?;
        let first = j * grid.columns;
        if m.index as usize != j / 2
            || m.flags != if j % 2 == 0 { 0x10000 } else { 0x30000 }
            || (j % 2 == 0 && read_be32_at(paper, 12 + 4 * j)? as usize != j)
        {
            return None;
        }
        if j < full {
            if m.line_start as usize != first
                || m.line_end as usize + 1 != first + grid.columns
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
            if m.line_start as usize != expected
                || m.line_end as usize != rows.len() + 1 + (j - full)
                || read_be32_at(marks, at + 50)? != 0
            {
                return None;
            }
        }
    }
    (read_be32_at(paper, 12 + 4 * count)? as usize == count).then_some(())
}

pub(super) fn project(doc: &Document, line: &[u8]) -> Option<ColumnPages> {
    let grid = Grid::read(doc)?;
    let flow = doc.document_text_flow()?;
    let data = raw_stream_bytes(doc, "/DocumentText")?;
    let end = flow.source_span().unit_end();
    let mut rows: Vec<_> = LineMarkDeltas::new(line).intervals().collect();
    if data.get(20..28)? != b"TextV.01"
        || flow.source_span().unit_start() != BASE_UNIT
        || (read_be32_at(data, 28)? as usize).checked_add(BASE_UNIT)? != end
        || usize::from(read_be16_at(line, 16)?) + 1 != rows.len()
    {
        return None;
    }
    if rows.last()?.unit_end >= end {
        return None;
    }
    validate_panels(doc, &grid, &rows)?;
    recover_last_panel(line, data, end, &mut rows, grid.columns)?;
    let runs = source_runs(doc, false)?;
    if runs.is_empty() || !current_text(doc, &runs) {
        return None;
    }
    let paragraphs = document_paragraph_texts(doc);
    let mut pages = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let mut header = false;
        for event in flow.events_overlapping(row.unit_start..row.unit_end) {
            if event.kind() == DocumentTextFlowKind::Text {
                continue;
            }
            if event.unit_start() != row.unit_start
                || event.unit_end() > row.unit_end
                || !matches!(
                    event.raw_words(),
                    [28, 16, 10, 0, 65535, 0, 10, 0, 16, 31]
                        | [28, 16, 14, 0, 0x50, 2, 1, 65533, 65535, 0, 14, 0, 16, 31]
                )
            {
                return None;
            }
            header = true;
        }
        if row.flag_word > 3 || (row.flag_word & 2 != 0) != header {
            return None;
        }
        let range = native_page_source_line_range(row, &runs)?;
        let units = match range.paragraph {
            Some(p) => text_display_column_width(&text_by_char_range(
                &paragraphs.get(p)?.1,
                range.start,
                range.end,
            )),
            None if i + 1 == rows.len() && row.delta() == 11 => 0,
            None => return None,
        };
        if units > grid.half_cells + 2 {
            return None;
        }
        // One extra punctuation cell can share the available height.
        // Preserve the full text and leave the exact kinsoku rule open.
        let cell = u16::try_from(2 * grid.height / units.max(grid.half_cells) as u32).ok()?;
        let panel = i / grid.columns % 2;
        if i.is_multiple_of(2 * grid.columns) {
            pages.push(Vec::new());
        }
        let position = RecordedColumn {
            record: Some(i),
            right: grid.right.checked_sub(
                panel as u32 * grid.panel_step + (i % grid.columns) as u32 * grid.pitch,
            )?,
            top: grid.top + u32::from(cell.checked_sub(grid.font)?) / 2,
            font: grid.font,
            cell: Some(cell),
        };
        pages.last_mut()?.push(Column {
            paragraph: range.paragraph,
            chars: range.start..range.end,
            toc: None,
            position: Some(position),
        });
    }
    Some(ColumnPages {
        pages,
        grid: grid.half_cells,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_manuscript_recovery_requires_one_break_and_two_exact_resets() {
        let mut data = vec![0; BASE_UNIT * 2];
        let marker = [28u16, 16, 10, 0, 65535, 0, 10, 0, 16, 31];
        let text = [65, 66, 67, 10]
            .into_iter()
            .chain(marker)
            .chain([68, 69, 10])
            .chain(marker);
        data.extend(text.flat_map(u16::to_be_bytes));
        let end = data.len() / 2;
        let mut line = vec![0; HEADER_BYTES];
        line[9] = 3;
        // Body offsets 0..2, reset at 2, 2..4, 4..16, 16..17,
        // and the empty 10-unit header plus its one terminal unit.
        for (d, f) in [(2_i16, 3_u16), (-3, 1), (17, 2), (1, 0), (11, 2), (-29, 2)] {
            line.extend(d.to_be_bytes());
            line.extend(f.to_be_bytes());
        }
        let check = |l: &[u8], t: &[u8]| {
            let mut rows: Vec<_> = LineMarkDeltas::new(l).intervals().collect();
            recover_last_panel(l, t, end, &mut rows, 5)?;
            Some(
                rows.into_iter()
                    .map(|r| (r.unit_end - BASE_UNIT, r.flag_word))
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(
            check(&line, &data),
            Some(vec![(2, 3), (4, 1), (16, 2), (17, 0), (28, 2)])
        );
        for n in 0..line.len() {
            assert!(check(&line[..n], &data).is_none());
        }
        for n in [9, 23, 25, 27, 33, 37, 39, 41] {
            line[n] ^= 1;
            assert!(check(&line, &data).is_none(), "byte {n}");
            line[n] ^= 1;
        }
        for unit in [2, 3, 4, 5, 6, 8, 10, 13, 14, 15] {
            let mut changed = data.clone();
            changed[(BASE_UNIT + unit) * 2 + 1] = 0;
            assert!(check(&line, &changed).is_none(), "unit {unit}");
        }
    }
}
