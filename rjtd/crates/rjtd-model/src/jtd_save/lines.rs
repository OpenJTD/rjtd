//! Measured 0915 rows and fixed84 page records for a named body.
//! The editor supplies source-aligned starts after shaping and wrapping.
//! Row capacities are independent of the number of displayed sheets.
use super::*;
use rjtd_core::document_text::map_document_text;
use rjtd_core::layout_mark::{
    PageMarkFamily,
    line_mark::{BASE_UNIT, LineMarkDeltas},
    parse_page_mark,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JtdLineStart {
    pub unit_start: usize,
    pub page_start: bool,
}

const LINE: &str = "/LineMark";
const PAGE: &str = "/PageMark";
const PAPER: &str = "/PaperMark";
fn invalid() -> Error {
    Error::Unsupported("invalid or unsupported JTD line layout")
}
fn put(dst: &mut Vec<u8>, v: usize) -> Result<()> {
    dst.extend(u32::try_from(v).map_err(|_| invalid())?.to_be_bytes());
    Ok(())
}
fn content_end(data: &[u8]) -> Result<usize> {
    if !data.starts_with(b"SsmgV.01") || data.get(20..28) != Some(&b"TextV.01"[..]) {
        return Err(invalid());
    }
    let n = u32::from_be_bytes(data.get(28..32).ok_or_else(invalid)?.try_into().unwrap()) as usize;
    if n > data.len() / 2 - BASE_UNIT {
        return Err(invalid());
    }
    Ok(BASE_UNIT + n)
}
fn make_lines(body: &[u8], rows: &[JtdLineStart]) -> Result<(Vec<u8>, Vec<usize>)> {
    let end = content_end(body)?;
    if rows.is_empty()
        || rows.len() >= usize::from(u16::MAX)
        || rows[0].unit_start != BASE_UNIT
        || !rows[0].page_start
    {
        return Err(invalid());
    }
    let map = map_document_text(body);
    if !map.has_linear_source_order() {
        return Err(invalid());
    }
    let get = |pos: usize| u16::from_be_bytes([body[pos * 2], body[pos * 2 + 1]]);
    // No literal paragraph separator or forced page turn may be swallowed.
    let mut required = std::collections::BTreeMap::new();
    // In a verified grid a vertical continuation includes LF inside the
    // cell interval. The physical line ends at the following 000e sentinel.
    let grids = if map.records().iter().any(|r| r.class() == 48) {
        rjtd_core::document_text::read_table_sources(body).ok_or_else(invalid)?
    } else {
        Vec::new()
    };
    for e in map.entries() {
        if e.kind() == DocumentTextMapKind::TextRun {
            for i in e.unit_start()..e.unit_end() {
                if get(i) == 10 {
                    let k = grids.partition_point(|t| t.units.end <= i);
                    if grids.get(k).is_some_and(|t| t.units.contains(&i)) {
                        continue;
                    }
                    required.insert(i + 1, false);
                }
            }
        } else if e.kind() == DocumentTextMapKind::ControlBoundary
            && matches!(get(e.unit_start()), 12 | 14)
        {
            required.insert(e.unit_end(), get(e.unit_start()) == 12);
        }
        if required.len() > rows.len() {
            return Err(invalid());
        }
    }
    let mut lines = vec![9, 21, 0, 0, 0, 1];
    for n in [rows.len() + 1, rows.len() + 1, rows.len()] {
        put(&mut lines, n)?;
    }
    let mut pages = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let at = r.unit_start;
        let stop = rows.get(i + 1).map_or(end + 1, |r| r.unit_start);
        if at > end
            || stop <= at
            || stop > end + 1
            || stop - at > i16::MAX as usize
            || (at < end && (0xdc00..=0xdfff).contains(&get(at)))
        {
            return Err(invalid());
        }
        let hard = required.remove(&at);
        let idx = grids.partition_point(|g| g.units.end <= at);
        if let Some(grid) = grids.get(idx).filter(|g| g.units.contains(&at)) {
            // Measured grid rows are indivisible, including vertical joins.
            // A new sheet starts on the upper rule, never in the cell text.
            if !grid.rows.iter().any(|row| {
                row.boundary == at
                    || !r.page_start
                        && (row.data == at || row.extra_lines.binary_search(&at).is_ok())
            }) && (at != grid.footer || r.page_start)
            {
                return Err(invalid());
            }
        } else if at != BASE_UNIT && hard.is_none() {
            let entries = map.entries();
            let idx = entries.partition_point(|e| e.unit_end() <= at);
            let literal = entries
                .get(idx)
                .is_some_and(|e| e.unit_start() <= at && e.kind() == DocumentTextMapKind::TextRun);
            // A wrapped annotation, note or picture starts at the parent
            // record. Its inline children are never separate wrap targets.
            let records = map.records();
            let k = records.partition_point(|r| r.source_span().unit_start() < at);
            if !literal
                && !records
                    .get(k)
                    .is_some_and(|r| r.source_span().unit_start() == at && r.class() == 0)
            {
                return Err(invalid());
            }
        }
        if r.page_start {
            pages.push(i);
        }
        if hard == Some(true) && !r.page_start {
            return Err(invalid());
        }
        let mut flags = u16::from(r.page_start);
        if i == 0 || hard.is_some() {
            flags |= 2;
        }
        if stop <= end && get(stop - 1) == 12 {
            flags |= 0x80;
        }
        lines.extend(((stop - at) as i16).to_be_bytes());
        lines.extend(flags.to_be_bytes());
    }
    if !required.is_empty() || pages.len() > 1024 {
        return Err(invalid());
    }
    let reset = (end.wrapping_sub(BASE_UNIT) as i16)
        .wrapping_neg()
        .wrapping_sub(2);
    lines.extend(reset.to_be_bytes());
    lines.extend(2u16.to_be_bytes());
    let check = LineMarkDeltas::new(&lines);
    if check.complete_count() != Some(rows.len() + 1)
        || !check
            .intervals()
            .take(rows.len())
            .map(|v| (v.unit_start, v.flag_word & 1 != 0))
            .eq(rows.iter().map(|v| (v.unit_start, v.page_start)))
    {
        return Err(invalid());
    }
    Ok((lines, pages))
}

fn checked_old(lines: &[u8], page: &[u8], paper: Option<&[u8]>, old_end: usize) -> Result<usize> {
    let marks = LineMarkDeltas::new(lines);
    let n = marks.complete_count().ok_or_else(invalid)?;
    if n < 2
        || lines.len() != 18 + 4 * n
        || !lines.starts_with(&[9, 21, 0, 0, 0, 1, 0, 0])
        || lines[10..14] != (n as u32).to_be_bytes()
        || lines[14..18] != ((n - 1) as u32).to_be_bytes()
        || marks.record(n - 1).is_none_or(|(_, f)| f != 2)
    {
        return Err(invalid());
    }
    let mut count = 0;
    let mut last = BASE_UNIT;
    for v in marks.intervals().take(n - 1) {
        if v.flag_word & !0x83 != 0 || v.unit_start != last {
            return Err(invalid());
        }
        last = v.unit_end;
        count += 1;
    }
    if count != n - 1 || last != old_end + 1 {
        return Err(invalid());
    }
    let p = parse_page_mark(page)?;
    let m = p.entries().len();
    if p.family() != PageMarkFamily::Fixed84
        || m == 0
        || m > 1026
        || p.header().count_value() as usize != m
        || p.header().last_index_value() as usize != m - 1
    {
        return Err(invalid());
    }
    let mut next = 0;
    for (i, e) in p.entries().iter().enumerate() {
        if e.index() != Some(i as u32)
            || e.flags() != Some(0x10000)
            || e.line_start() != Some(next)
            || e.line_end().is_none_or(|end| end < next)
        {
            return Err(invalid());
        }
        next = e.line_end().unwrap().checked_add(1).ok_or_else(invalid)?;
    }
    if let Some(data) = paper {
        if data.len() != 12 + 8 * m
            || data[..4] != page[..4]
            || data[4..8] != 12u32.to_be_bytes()
            || data[8..12] != page[8..12]
        {
            return Err(invalid());
        }
        for (i, e) in data[12..].as_chunks::<8>().0.iter().enumerate() {
            if e[..4] != (i as u32).to_be_bytes() || !matches!(&e[4..], [0, 1, 0, 0 | 16]) {
                return Err(invalid());
            }
        }
    }
    Ok(m)
}

fn make_pages(
    original: Option<&[u8]>,
    font: u16,
    starts: &[usize],
    last: usize,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let slots = original
        .map_or(0, |b| (b.len() - 12) / 84)
        .max(starts.len() + 2);
    let mut pages = Vec::new();
    let mut paper = Vec::new();
    for (data, stride) in [(&mut pages, 16usize), (&mut paper, 12)] {
        put(data, slots)?;
        put(data, stride)?;
        put(data, slots - 1)?;
    }
    // Preserve prior page-specific payloads, even when the last used page
    // moves backwards. New rows inherit only the verified primary metrics.
    let mut next = 0;
    for i in 0..slots {
        let count = if i + 1 == slots {
            1
        } else if let Some(&start) = starts.get(i) {
            if next != start {
                return Err(invalid());
            }
            starts.get(i + 1).copied().unwrap_or(last) - start
        } else {
            1
        };
        put(&mut pages, i)?;
        put(&mut pages, 0x10000)?;
        put(&mut pages, next)?;
        next += count;
        put(&mut pages, next - 1)?;
        if let Some(row) = original
            .and_then(|raw| raw.get(12 + 84 * i..12 + 84 * (i + 1)))
            .filter(|r| i >= starts.len() || r[16..] != [0; 68])
        {
            pages.extend(&row[16..]);
        } else {
            let mut tail = [0; 68];
            if let Some(raw) = original {
                tail[..28].copy_from_slice(&raw[28..56]);
            } else {
                for offset in [4, 10, 18, 20, 22] {
                    tail[offset..offset + 2].copy_from_slice(&font.to_be_bytes());
                }
                let gap = (u32::from(font) * 6 / 10) as u16;
                tail[12..14].copy_from_slice(&gap.to_be_bytes());
                tail[24..26].copy_from_slice(&255u16.to_be_bytes());
                tail[26..28]
                    .copy_from_slice(&font.checked_add(gap).ok_or_else(invalid)?.to_be_bytes());
            }
            pages.extend(tail);
        }
        put(&mut paper, i)?;
        put(&mut paper, if i < starts.len() { 0x10010 } else { 0x10000 })?;
    }
    let check = parse_page_mark(&pages)?;
    if check.family() != PageMarkFamily::Fixed84 || check.entries().len() != slots {
        return Err(invalid());
    }
    Ok((pages, paper))
}

impl Document {
    /// Source rows whose body, deltas, paragraph starts and both page tables
    /// agree with the measured writer. A stale or partial cache is inadmissible.
    pub fn checked_line_layout(&self) -> Option<Vec<JtdLineStart>> {
        let body = crate::document_text_raw_stream(self)?;
        let line = crate::raw_stream_bytes(self, LINE)?;
        let page = crate::raw_stream_bytes(self, PAGE)?;
        let paper = crate::raw_stream_bytes(self, PAPER)?;
        checked_old(line, page, Some(paper), content_end(body).ok()?).ok()?;
        let marks = LineMarkDeltas::new(line);
        let n = marks.complete_count()?.checked_sub(1)?;
        let rows = marks
            .intervals()
            .take(n)
            .map(|v| JtdLineStart {
                unit_start: v.unit_start,
                page_start: v.flag_word & 1 != 0,
            })
            .collect::<Vec<_>>();
        let (reconstructed, starts) = make_lines(body, &rows).ok()?;
        if line != reconstructed {
            return None;
        }
        let (pages, sheets) = make_pages(
            Some(page),
            self.default_font_size_mm100_candidate()?,
            &starts,
            n,
        )
        .ok()?;
        (pages == page && sheets == paper).then_some(rows)
    }

    /// Save measured rows in the current body. The first row and the first
    /// row of every following sheet must have page_start set. Pass a new
    /// literal body to grow beyond the old row slots in the same transaction.
    /// Mixed sections, indexed streams and unrecognized caches are excluded.
    pub fn prepare_original_line_layout(
        &self,
        text: Option<&str>,
        rows: &[JtdLineStart],
        limit: usize,
    ) -> Result<Vec<u8>> {
        self.save_rows(text, None, rows, limit)
    }

    /// Insert, update or remove bounded rule grids in a literal named body.
    /// Use the physical offsets of create_jtd_with_tables(text,tables,limit)
    /// for the measured row plan. No existing style or unknown stream may
    /// be discarded while making the conversion.
    pub fn prepare_original_table_layout(
        &self,
        text: &str,
        tables: &[crate::JtdTableSpec],
        rows: &[JtdLineStart],
        limit: usize,
    ) -> Result<Vec<u8>> {
        self.save_rows(Some(text), Some(tables), rows, limit)
    }

    fn save_rows(
        &self,
        text: Option<&str>,
        tables: Option<&[crate::JtdTableSpec]>,
        rows: &[JtdLineStart],
        limit: usize,
    ) -> Result<Vec<u8>> {
        let source = self.writable_source()?;
        check_size(source.bytes(), limit)?;
        let entries = source.directory_entries()?;
        let get = |path| {
            stream_id(&entries, path)?
                .map(|id| read(source, id, limit))
                .transpose()
        };
        let original = get(DOCUMENT_TEXT_PATH)?.ok_or_else(invalid)?;
        let old_end = content_end(&original)?;
        if self.section_source_candidate().is_some()
            || stream_id(&entries, rjtd_core::style_stream::PAGE_LAYOUT_STYLE_PATH)?.is_some()
        {
            return Err(invalid());
        }
        let old_lines = get(LINE)?;
        let old_page = get(PAGE)?;
        let old_paper = get(PAPER)?;
        match (&old_lines, &old_page, &old_paper) {
            (Some(l), Some(p), s) => {
                checked_old(l, p, s.as_deref(), old_end)?;
            }
            (None, None, None) => {}
            _ => return Err(invalid()),
        }
        let mut changes = Vec::new();
        let rewritten;
        let body = if let Some(specs) = tables {
            if stream_id(&entries, "/FootnoteLink")?.is_some()
                || !self.image_frame_candidates().is_empty()
            {
                return Err(invalid());
            }
            rewritten = rjtd_core::document_text::rewrite_table_document_text(
                &original,
                text.ok_or_else(invalid)?,
                specs,
                limit,
            )?;
            &rewritten
        } else if let Some(new) = text {
            let map = map_document_text(&original);
            if map
                .entries()
                .iter()
                .any(|e| e.kind() != DocumentTextMapKind::TextRun)
                || !map.records().is_empty()
                || stream_id(&entries, "/FootnoteLink")?.is_some()
                || !self.image_frame_candidates().is_empty()
            {
                return Err(invalid());
            }
            let old = map.entries().iter().map(|e| e.text()).collect::<String>();
            if old.encode_utf16().count() != old_end - BASE_UNIT {
                return Err(invalid());
            }
            let (prefix, expected, replacement) = difference(&old, new);
            if old == new {
                &original
            } else {
                let edit = DocumentTextEdit {
                    unit_start: BASE_UNIT + old[..prefix].encode_utf16().count(),
                    expected,
                    replacement,
                };
                rewritten = rewrite_document_text(&original, &[edit], limit)?.into_bytes();
                &rewritten
            }
        } else {
            &original
        };
        let (line, pages) = make_lines(body, rows)?;
        let font = self
            .default_font_size_mm100_candidate()
            .ok_or_else(invalid)?;
        let (page, paper) = make_pages(old_page.as_deref(), font, &pages, rows.len())?;
        if original != *body {
            changes.push((DOCUMENT_TEXT_PATH.into(), body.clone()));
        }
        changes.extend([
            (LINE.into(), line),
            (PAGE.into(), page),
            (PAPER.into(), paper),
        ]);
        let bytes = self.related_streams(&changes, limit)?;
        let result = verify(bytes, body, Some(self))?;
        if tables.is_none()
            && let Some(text) = text
            && crate::document_text_with_source_breaks(&read_document_text_payload(&result)?)
                != text
        {
            return Err(invalid());
        }
        Ok(result)
    }
}
