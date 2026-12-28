//! Bounded 008f rule rows and class-30 intervals. Vertical continuations
//! need both an interrupted rule and an explicit 00ff interval. A missing
//! border alone is never treated as a merge. Intervals across columns stay
//! opaque because no controlled sample establishes that encoding.
use super::*;
use controls::{row, words};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JtdCellSpec {
    pub alignment: JtdAlignment,
    /// Must be one. Horizontal spans have no verified record form.
    pub columns: usize,
    pub rows: usize,
}
impl Default for JtdCellSpec {
    fn default() -> Self {
        Self {
            alignment: JtdAlignment::Left,
            columns: 1,
            rows: 1,
        }
    }
}

/// Zero-based LF row in the input string. Each cell is one tab-delimited
/// value. A covered slot must be empty and use the default cell spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JtdTableSpec {
    pub first_row: usize,
    pub rows: Vec<Vec<JtdCellSpec>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JtdTableCellSource {
    pub units: Range<usize>,
    /// Additional physical cells joined by explicit hard breaks.
    pub continuations: Vec<Range<usize>>,
    pub spec: JtdCellSpec,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JtdTableRowSource {
    pub boundary: usize,
    pub data: usize,
    pub format: JtdParagraphFormat,
    /// Offset of the geometry after optional paragraph items.
    pub geometry: usize,
    pub extra_lines: Vec<usize>,
    pub cells: Vec<JtdTableCellSource>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JtdTableSource {
    pub units: Range<usize>,
    pub rows: Vec<JtdTableRowSource>,
    pub footer: usize,
    pub trailing_break: bool,
}

fn invalid_grid() -> Error {
    Error::InvalidData("invalid or unsupported JTD table structure".into())
}
const EXTENT: u16 = 160;
const RIGHT: u16 = EXTENT - 2;
fn pitch(n: usize) -> u16 {
    2 * (78 / n as u16)
}
fn marker(out: &mut Vec<u8>, left: u16, right: u16, align: u16) {
    words(
        out,
        &[
            28,
            48,
            12,
            0,
            left,
            right,
            align,
            if matches!(align, 1 | 2) { 2 } else { 0 },
            12,
            0,
            48,
            31,
        ],
    );
}
fn end_line(out: &mut Vec<u8>, cols: usize, line_break: bool) {
    marker(out, 2 + pitch(cols) * cols as u16, EXTENT, 255);
    if line_break {
        words(out, &[14]);
    }
}

struct Grid<'a> {
    cells: &'a [Vec<JtdCellSpec>],
    // Starting row of the cell occupying this slot in the same column.
    owners: Vec<Vec<usize>>,
    cols: usize,
}
// Only the fixed pitch item has been observed before a table's 0x8f
// geometry. Other paragraph items require their own table evidence.
fn table_items(format: JtdParagraphFormat) -> Result<Vec<u16>> {
    if !matches!(
        format.line,
        JtdLineSpacing::Inherit | JtdLineSpacing::FixedMm100(_)
    ) || format
        != (JtdParagraphFormat {
            line: format.line,
            ..Default::default()
        })
    {
        return Err(invalid_grid());
    }
    format.items()
}

impl<'a> Grid<'a> {
    fn new(cells: &'a [Vec<JtdCellSpec>]) -> Result<Self> {
        let cols = cells.first().ok_or_else(invalid_grid)?.len();
        if !(1..=20).contains(&cols) || cells.len() > 100 || cells.iter().any(|r| r.len() != cols) {
            return Err(invalid_grid());
        }
        let mut owners = (0..cells.len()).map(|i| vec![i; cols]).collect::<Vec<_>>();
        for (i, line) in cells.iter().enumerate() {
            for (j, &cell) in line.iter().enumerate() {
                if owners[i][j] != i {
                    if cell != JtdCellSpec::default() {
                        return Err(invalid_grid());
                    }
                    continue;
                }
                if cell.columns != 1 || cell.rows == 0 || cell.rows > cells.len() - i {
                    return Err(invalid_grid());
                }
                for slots in &mut owners[i + 1..i + cell.rows] {
                    slots[j] = i;
                }
            }
        }
        Ok(Self {
            cells,
            owners,
            cols,
        })
    }

    fn header(&self, i: usize, rule: bool, format: JtdParagraphFormat) -> Result<Vec<u8>> {
        let step = pitch(self.cols);
        let mut fields = table_items(format)?;
        fields.extend([0x8f, 3 + 4 * (self.cols as u16 + 1), EXTENT, 0, 0]);
        for j in 0..=self.cols {
            let up = !rule || i != 0;
            let down = i < self.cells.len();
            let across = rule && j < self.cols && (i == self.cells.len() || self.owners[i][j] == i);
            let flags = 0x10 | u16::from(up) | (u16::from(down) << 1) | (u16::from(across) << 2);
            let span = if j == self.cols {
                RIGHT - 1 - step * j as u16
            } else {
                step - 2
            };
            fields.extend([flags, 0, if across { 20 } else { 0 }, span]);
        }
        row(&fields)
    }

    fn encode(
        &self,
        dst: &mut Vec<u8>,
        last_break: bool,
        limit: usize,
        format: impl Fn(usize) -> JtdParagraphFormat,
        count: impl Fn(usize, usize) -> usize,
        mut value: impl FnMut(usize, usize, usize, &mut Vec<u8>) -> Result<()>,
    ) -> Result<()> {
        let step = pitch(self.cols);
        for i in 0..=self.cells.len() {
            dst.extend(self.header(i, true, JtdParagraphFormat::default())?);
            if let Some(owners) = self.owners.get(i) {
                for (j, &r) in owners.iter().enumerate() {
                    if r < i {
                        marker(dst, 2 + step * j as u16, step * (j + 1) as u16, 255);
                        words(dst, &[10]);
                    }
                }
            }
            end_line(dst, self.cols, i < self.cells.len() || last_break);
            check_limit(dst.len(), limit)?;
            if i == self.cells.len() {
                break;
            }
            let lines = (0..self.cols)
                .map(|j| count(i, j))
                .max()
                .ok_or_else(invalid_grid)?;
            if !(1..=4096).contains(&lines) {
                return Err(invalid_grid());
            }
            for line in 0..lines {
                let style = if line == 0 {
                    format(i)
                } else {
                    JtdParagraphFormat::default()
                };
                dst.extend(self.header(i, false, style)?);
                for (j, &r) in self.owners[i].iter().enumerate() {
                    let cell = self.cells[r][j];
                    let align = match cell.alignment {
                        JtdAlignment::Left => 0,
                        JtdAlignment::Center => 1,
                        JtdAlignment::Right => 2,
                    };
                    let has_next = r == i && line + 1 < count(i, j);
                    marker(dst, 2 + step * j as u16, step * (j + 1) as u16, align);
                    if has_next {
                        let end = dst.len();
                        dst[end - 10..end - 8].copy_from_slice(&2u16.to_be_bytes());
                    }
                    if r == i && line < count(i, j) {
                        value(i, j, line, dst)?;
                    }
                    if has_next || line + 1 == lines && r + cell.rows > i + 1 {
                        words(dst, &[10]);
                    }
                    check_limit(dst.len(), limit)?;
                }
                end_line(dst, self.cols, true);
            }
        }
        check_limit(dst.len(), limit)
    }
}

pub fn create_table_document_text(
    text: &str,
    tables: &[JtdTableSpec],
    limit: usize,
) -> Result<Vec<u8>> {
    if tables.is_empty() {
        return create_document_text(text, limit);
    }
    if !literal(text) {
        return Err(invalid_grid());
    }
    check_limit(text.encode_utf16().count().saturating_mul(2), limit)?;
    let mut data = Vec::new();
    let mut lines = text.split('\n').enumerate().peekable();
    let mut pending = tables.iter().peekable();
    while let Some(&(index, _)) = lines.peek() {
        if let Some(table) = pending.next_if(|t| t.first_row == index) {
            let grid = Grid::new(&table.rows)?;
            let mut values = Vec::new();
            for owners in &grid.owners {
                let (_, s) = lines.next().ok_or_else(invalid_grid)?;
                let mut cells = s.split('\t');
                let mut row = Vec::with_capacity(grid.cols);
                for owner in owners {
                    let value = cells.next().ok_or_else(invalid_grid)?;
                    if *owner != values.len() && !value.is_empty() {
                        return Err(invalid_grid());
                    }
                    if value.matches('\u{2028}').take(4096).count() >= 4096 {
                        return Err(invalid_grid());
                    }
                    row.push(value.split('\u{2028}').collect::<Vec<_>>());
                }
                if cells.next().is_some() {
                    return Err(invalid_grid());
                }
                values.push(row);
            }
            grid.encode(
                &mut data,
                lines.peek().is_some(),
                limit,
                |_| JtdParagraphFormat::default(),
                |i, j| values[i][j].len(),
                |i, j, k, out| {
                    out.extend(encoded(values[i][j][k]));
                    Ok(())
                },
            )?;
        } else {
            let (_, line) = lines.next().ok_or_else(invalid_grid)?;
            data.extend(encoded(line));
            if lines.peek().is_some() {
                words(&mut data, &[10]);
            }
        }
        check_limit(data.len(), limit)?;
    }
    if pending.next().is_some() {
        return Err(invalid_grid());
    }
    let n = data.len() / 2;
    styles::push_run(&mut data, n)?;
    let stream = storage::new_named(n, data, limit)?;
    let tables_read = read_table_sources(&stream).ok_or_else(invalid_grid)?;
    if tables_read.len() != tables.len()
        || !tables_read.iter().zip(tables).all(|(got, expected)| {
            got.rows.len() == expected.rows.len()
                && got
                    .rows
                    .iter()
                    .zip(&expected.rows)
                    .all(|(row, spec)| row.cells.iter().map(|c| c.spec).eq(spec.iter().copied()))
        })
    {
        return Err(invalid_grid());
    }
    Ok(stream)
}

// The scan obtains only candidate intervals. Re-encoding every control is
// required before exposing a grid. Unrecognized row items cannot be dropped.
struct Scan<'a> {
    bytes: &'a [u8],
    records: std::iter::Peekable<std::vec::IntoIter<Range<usize>>>,
    end: usize,
}
impl Scan<'_> {
    fn word(&self, i: usize) -> Option<u16> {
        Some(u16::from_be_bytes(
            self.bytes.get(2 * i..2 * i + 2)?.try_into().ok()?,
        ))
    }
    fn header(&mut self, cols: usize) -> Option<(usize, u16, JtdParagraphFormat, usize)> {
        let r = self.records.next()?;
        let extra = r.len().checked_sub(19 + cols * 4)?;
        let geometry = r.start + extra;
        if extra > 64 || self.word(r.start + 1)? != 16 || self.word(geometry + 4)? != 0x8f {
            return None;
        }
        let format = if extra == 0 {
            JtdParagraphFormat::default()
        } else {
            let fields = (r.start + 4..geometry + 4)
                .map(|i| self.word(i))
                .collect::<Option<Vec<_>>>()?;
            let mut w = vec![28, 16, (10 + extra) as u16, 0];
            w.extend(fields);
            w.extend([0xffff, 0, (10 + extra) as u16, 0, 16, 31]);
            JtdParagraphFormat::from_record(&w)?
        };
        Some((
            r.start,
            self.word(geometry + 9 + cols * 4)?,
            format,
            geometry,
        ))
    }
    fn cells(&mut self, cols: usize) -> Option<(Vec<Interval>, usize)> {
        let step = usize::from(pitch(cols));
        let mut out = Vec::new();
        loop {
            let r = self.records.next()?;
            if r.len() != 12 || self.word(r.start + 1)? != 48 {
                return None;
            }
            let left = self.word(r.start + 4)?;
            if self.word(r.start + 5)? == EXTENT {
                let end = r.end + usize::from(r.end < self.end && self.word(r.end)? == 14);
                return Some((out, end));
            }
            if out.len() >= cols {
                return None;
            }
            let col = usize::from(left.checked_sub(2)?) / step;
            let stop = usize::from(self.word(r.start + 5)?) / step;
            if stop != col + 1 || stop > cols {
                return None;
            }
            let align = self.word(r.start + 6)?;
            let next = self.records.peek()?.start;
            if next < r.end {
                return None;
            }
            let until = next - usize::from(next > r.end && self.word(next - 1)? == 10);
            out.push(Interval {
                col,
                align,
                units: r.end..until,
                continued: until != next,
            });
        }
    }
    fn grid(&mut self) -> Option<JtdTableSource> {
        let first = self.records.peek()?.clone();
        let cols = first.len().checked_sub(19)? / 4;
        if !(1..=20).contains(&cols) {
            return None;
        }
        let mut rows: Vec<JtdTableRowSource> = Vec::new();
        let mut owners = vec![0; cols];
        let (footer, end) = loop {
            let (boundary, tag, _, _) = self.header(cols)?;
            let (joins, after) = self.cells(cols)?;
            if tag == 0x11 && !rows.is_empty() && joins.is_empty() {
                break (boundary, after);
            }
            let i = rows.len();
            if i >= 100 || tag != if i == 0 { 0x12 } else { 0x13 } {
                return None;
            }
            let mut continuation = vec![false; cols];
            for join in joins {
                if i == 0 || join.align != 255 || !join.units.is_empty() || continuation[join.col] {
                    return None;
                }
                let anchor = &mut rows.get_mut(owners[join.col])?.cells[join.col].spec;
                anchor.rows += 1;
                continuation[join.col] = true;
            }
            let (data, tag, format, geometry) = self.header(cols)?;
            if tag != 0x13 {
                return None;
            }
            let (intervals, _) = self.cells(cols)?;
            let mut more = vec![false; cols];
            let mut cells = Vec::with_capacity(cols);
            for p in intervals {
                if p.col != cells.len() {
                    return None;
                }
                let alignment = match p.align {
                    0 => JtdAlignment::Left,
                    1 => JtdAlignment::Center,
                    2 => JtdAlignment::Right,
                    _ => return None,
                };
                let spec = if continuation[p.col] {
                    if !p.units.is_empty() {
                        return None;
                    }
                    JtdCellSpec::default()
                } else {
                    owners[p.col] = i;
                    JtdCellSpec {
                        alignment,
                        columns: 1,
                        rows: 1,
                    }
                };
                more[p.col] = p.continued;
                cells.push(JtdTableCellSource {
                    units: p.units,
                    continuations: Vec::new(),
                    spec,
                });
            }
            if cells.len() != cols {
                return None;
            }
            let mut extra_lines = Vec::new();
            // Another data row begins with a normal interval, not a rule or
            // an explicit 00ff vertical-merge continuation.
            while let Some(header) = self.records.peek().cloned() {
                if self.word(header.end + 1)? != 48 || self.word(header.end + 6)? == 255 {
                    break;
                }
                if !more.iter().any(|x| *x) || extra_lines.len() >= 4095 {
                    return None;
                }
                let (extra, tag, _, _) = self.header(cols)?;
                if tag != 0x13 {
                    return None;
                }
                extra_lines.push(extra);
                let (parts, _) = self.cells(cols)?;
                for p in parts {
                    if more[p.col] {
                        cells[p.col].continuations.push(p.units);
                    } else if !p.units.is_empty() || p.continued {
                        return None;
                    }
                    more[p.col] = p.continued;
                }
            }
            rows.push(JtdTableRowSource {
                boundary,
                data,
                geometry,
                format,
                extra_lines,
                cells,
            });
        };
        let units = first.start..end;
        let trailing_break = self.word(end - 1)? == 14;
        let spec = rows
            .iter()
            .map(|row| row.cells.iter().map(|c| c.spec).collect())
            .collect::<Vec<_>>();
        let original = self.bytes.get(2 * units.start..2 * end)?;
        let mut reconstructed = Vec::new();
        Grid::new(&spec)
            .ok()?
            .encode(
                &mut reconstructed,
                trailing_break,
                original.len(),
                |i| rows[i].format,
                |i, j| 1 + rows[i].cells[j].continuations.len(),
                |i, j, k, out| {
                    let cell = &rows[i].cells[j];
                    let r = if k == 0 {
                        &cell.units
                    } else {
                        &cell.continuations[k - 1]
                    };
                    out.extend(
                        self.bytes
                            .get(2 * r.start..2 * r.end)
                            .ok_or_else(invalid_grid)?,
                    );
                    Ok(())
                },
            )
            .ok()?;
        if original != reconstructed {
            return None;
        }
        Some(JtdTableSource {
            units,
            rows,
            footer,
            trailing_break,
        })
    }
}
struct Interval {
    continued: bool,
    col: usize,
    align: u16,
    units: Range<usize>,
}

/// Exact physical intervals in a linear named body. Unknown table profiles
/// must follow the ordinary loss-preserving source path instead.
pub fn read_table_sources(bytes: &[u8]) -> Option<Vec<JtdTableSource>> {
    let map = map_document_text(bytes);
    let span = map.content_span()?;
    if span.unit_start() != 16 || !map.has_linear_source_order() {
        return None;
    }
    let records = map
        .records()
        .iter()
        .filter(|r| matches!(r.class(), 16 | 48))
        .map(|r| {
            let s = r.source_span();
            s.unit_start()..s.unit_end()
        })
        .collect::<Vec<_>>();
    let mut scan = Scan {
        bytes,
        records: records.into_iter().peekable(),
        end: span.unit_end(),
    };
    let mut out = Vec::new();
    while let Some(r) = scan.records.peek().cloned() {
        if scan.word(r.start + 1)? == 16 && scan.word(r.start + 4)? == 0x8f {
            out.push(scan.grid()?);
        } else if scan.word(r.start + 1)? == 48 {
            return None;
        } else {
            scan.records.next();
        }
    }
    Some(out)
}

/// Convert literal rows to verified grid intervals or change a recognized
/// grid. Keep the original storage profile and style tail. A property inside
/// a length-changing replacement, a hidden control, or a partial grid blocks
/// the operation; explicit small source edits remain available.
pub fn rewrite_table_document_text(
    data: &[u8],
    text: &str,
    tables: &[JtdTableSpec],
    limit: usize,
) -> Result<Vec<u8>> {
    check_limit(data.len(), limit)?;
    let (storage, parts) = storage::parts(data)?;
    let [part] = parts.as_slice() else {
        return Err(invalid_grid());
    };
    if part.start != 16 || matches!(storage, storage::Storage::Indexed(..)) {
        return Err(invalid_grid());
    }
    let old_grids = read_table_sources(data).ok_or_else(invalid_grid)?;
    if old_grids
        .iter()
        .flat_map(|g| &g.rows)
        .any(|r| r.format != JtdParagraphFormat::default() || !r.extra_lines.is_empty())
    {
        // Full structural replacement has no row-attribute map. The editor
        // rebuilds only a proved, lossless compact source in this case.
        return Err(invalid_grid());
    }
    if old_grids.is_empty() && tables.is_empty() {
        return Err(invalid_grid());
    }
    let map = map_document_text(data);
    let inside = |start: usize, stop: usize| {
        let i = old_grids.partition_point(|t| t.units.end <= start);
        old_grids
            .get(i)
            .is_some_and(|t| t.units.contains(&start) && stop <= t.units.end)
    };
    if map.records().iter().any(|r| {
        let s = r.source_span();
        !matches!(r.class(), 16 | 48) || !inside(s.unit_start(), s.unit_end())
    }) || map.entries().iter().any(|e| match e.kind() {
        DocumentTextMapKind::TextRun => false,
        DocumentTextMapKind::ControlBoundary => {
            !matches!(e.code(), Some(14 | 28)) || !inside(e.unit_start(), e.unit_end())
        }
        _ => true,
    }) {
        return Err(invalid_grid());
    }
    let mut last = part.start;
    let valid_text = |range: Range<usize>, cell: bool| {
        let units = data[range.start * 2..range.end * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_be_bytes);
        char::decode_utf16(units).all(|c| {
            c.is_ok_and(|c| {
                (!cell && matches!(c, '\n' | '\t'))
                    || (!c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}' | '\u{fffc}'))
            })
        })
    };
    for g in &old_grids {
        if !valid_text(last..g.units.start, false)
            || g.rows
                .iter()
                .flat_map(|r| &r.cells)
                .any(|c| !valid_text(c.units.clone(), true))
        {
            return Err(invalid_grid());
        }
        last = g.units.end;
    }
    if !valid_text(last..part.start + part.units, false) {
        return Err(invalid_grid());
    }
    let next = create_table_document_text(text, tables, limit)?;
    let (_, layout) = storage::parts(&next)?;
    let count = layout[0].units;
    let mut payload = next[32..32 + 2 * count].to_vec();
    let old = &data[32..32 + 2 * part.units];
    if old == payload {
        return Ok(data.to_vec());
    }
    let new_grids = read_table_sources(&next).ok_or_else(invalid_grid)?;
    let mut anchors = Vec::new();
    if old_grids.len() == new_grids.len() {
        for (before, after) in old_grids.iter().zip(&new_grids) {
            anchors.push((before.units.start, after.units.start));
            if before.rows.len() == after.rows.len() {
                for (a, b) in before.rows.iter().zip(&after.rows) {
                    anchors.extend([(a.boundary, b.boundary), (a.data, b.data)]);
                    if a.cells.len() == b.cells.len() {
                        for (x, y) in a.cells.iter().zip(&b.cells) {
                            anchors.extend([
                                (x.units.start, y.units.start),
                                (x.units.end, y.units.end),
                            ]);
                        }
                    }
                }
            }
            anchors.extend([
                (before.footer, after.footer),
                (before.units.end, after.units.end),
            ]);
        }
    }
    anchors.push((16 + part.units, 16 + count));
    let mut at = (0, 0);
    let mut shifts = Vec::new();
    for (a, b) in anchors {
        let (a, b) = (a - 16, b - 16);
        let left = old.get(2 * at.0..2 * a).ok_or_else(invalid_grid)?;
        let right = payload.get(2 * at.1..2 * b).ok_or_else(invalid_grid)?;
        if left != right {
            let mut first = left
                .as_chunks::<2>()
                .0
                .iter()
                .zip(right.as_chunks::<2>().0.iter())
                .take_while(|(a, b)| a == b)
                .count();
            while first > 0 && (!is_boundary(left, first) || !is_boundary(right, first)) {
                first -= 1;
            }
            let mut tail = left[2 * first..]
                .as_rchunks::<2>()
                .1
                .iter()
                .rev()
                .zip(right[2 * first..].as_rchunks::<2>().1.iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            while tail > 0 && (!is_boundary(old, a - tail) || !is_boundary(&payload, b - tail)) {
                tail -= 1;
            }
            shifts.push(Shift {
                old: at.0 + first..a - tail,
                new: at.1 + first..b - tail,
            });
        }
        at = (a, b);
    }
    let mut removals = shifts.iter().filter(|s| s.new.is_empty());
    let styles = if removals.clone().next().is_some()
        && removals.all(|s| inside(16 + s.old.start, 16 + s.old.end))
    {
        // Only changes wholly inside an explicitly removed grid may coalesce.
        styles::rewrite_controls(part.styles, part.units, &payload, &shifts)?
    } else {
        styles::rewrite(part.styles, part.units, &payload, &shifts)?
    };
    check_limit(payload.len().saturating_add(styles.len()), limit)?;
    payload.extend(styles);
    storage::pack(storage, &parts, vec![(count, payload)], limit)
}

pub(super) fn replace_row_header(
    data: &[u8],
    grids: &[JtdTableSource],
    at: usize,
    format: JtdParagraphFormat,
) -> Result<controls::Piece> {
    let k = grids.partition_point(|g| g.units.end <= at);
    let grid = grids.get(k).ok_or_else(invalid_grid)?;
    let row_index = grid
        .rows
        .binary_search_by_key(&at, |r| r.data)
        .map_err(|_| invalid_grid())?;
    let current = &grid.rows[row_index];
    let mut fields = table_items(format)?;
    let end = current.geometry + 19 + 4 * current.cells.len();
    fields.extend(
        data[(current.geometry + 4) * 2..(end - 6) * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_be_bytes),
    );
    Ok(controls::Piece {
        range: at..end,
        payload: row(&fields)?,
    })
}
