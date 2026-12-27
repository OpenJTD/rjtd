//! Bounded fallback for older ruled sheets. Paragraph breaks inside cells
//! do not advance the physical row. Geometry remains a candidate.
use super::source::{
    char_offset_at_utf16_unit, native_page_source_intervals, native_page_source_runs,
};
use crate::document_text_text_style::document_view_style_payload;
use crate::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RuledSlot {
    x: u32,
    top: u32,
    width: u32,
    font: u16,
}

impl RuledSlot {
    pub(crate) const BASIS: &'static str = "legacy-ruled-sheet-candidate";

    pub(crate) fn placement(self) -> PageLayerTextPlacement {
        let y = f64::from(hundredth_millimeters_to_css_px(self.top));
        PageLayerTextPlacement {
            x: f64::from(hundredth_millimeters_to_css_px(self.x)),
            y,
            baseline: y + f64::from(APP_FONT_SIZE_PX),
        }
    }

    pub(crate) fn distance(self, x: f64, y: f64) -> f64 {
        let origin = self.placement();
        let right = origin.x + f64::from(hundredth_millimeters_to_css_px(self.width));
        let bottom = origin.y + f64::from(hundredth_millimeters_to_css_px(u32::from(self.font)));
        (x - x.clamp(origin.x, right)).hypot(y - y.clamp(origin.y, bottom))
    }

    pub(crate) fn font_size(self, text: &str) -> DocumentTextFontSize {
        let em = hundredth_millimeters_to_css_px(u32::from(self.font));
        let width = hundredth_millimeters_to_css_px(self.width);
        let columns = text_display_column_width(text).max(1) as f32;
        DocumentTextFontSize {
            px: em.min(width * 2.0 / columns),
            basis: "ruled-sheet-fit-candidate",
        }
    }
}

struct Slice {
    paragraph: usize,
    start: usize,
    end: usize,
    slot: RuledSlot,
}

pub(crate) struct RuledPage {
    layout: PageLayout,
    slices: Vec<Slice>,
}

impl RuledPage {
    pub(crate) fn line_count(&self) -> usize {
        self.slices.len()
    }

    pub(crate) fn apply(self, core: &mut DocumentCore) {
        let paragraphs = document_paragraph_texts(&core.document);
        let lines = self
            .slices
            .into_iter()
            .map(|slice| {
                let text =
                    text_by_char_range(&paragraphs[slice.paragraph].1, slice.start, slice.end);
                let mut line =
                    PageTextLine::new(text, Some(slice.paragraph), slice.start, slice.end);
                line.ruled_slot = Some(slice.slot);
                line
            })
            .collect();
        core.page_layout = self.layout;
        core.pages = vec![lines];
    }
}

struct Sheet {
    layout: PageLayout,
    columns: usize,
    left: u32,
    top: u32,
    body_width: u32,
    body_height: u32,
    gap: u32,
    font: u16,
    pitch: u32,
}

impl Sheet {
    fn read(doc: &Document) -> Option<Self> {
        let line = raw_stream_bytes(doc, "/LineMark")?;
        let paper = raw_stream_bytes(doc, "/PaperMark")?;
        let mark = raw_stream_bytes(doc, "/PageMark")?;
        // PaperMark is a profile guard, not a column count. The actual
        // column starts and page ranges must independently agree below.
        let columns = match (read_be16_at(line, 0)?, read_be32_at(paper, 16)?) {
            (0x0908, 0x10010) => 1,
            (0x0909, 0x20010) => 4,
            _ => return None,
        };
        let view = document_view_style_payload(doc, 0x1001)?;
        let margins = document_view_style_payload(doc, 0x1002)?;
        if !matches!(
            (columns, view.len(), margins.len()),
            (1, 266, 34) | (4, 267, 35)
        ) || margins[..2] != [0, 0xf8]
        {
            return None;
        }
        let (width, height) =
            page_size_mm100_from_encoded_shift8(read_be32_at(view, 2)?, read_be32_at(view, 6)?)?;
        let size = doc.page_size_mm100_candidate()?;
        if size != (width, height) || (width > height) != (columns > 1) {
            return None;
        }
        // The view's 00f8 margins can differ from a named page style.
        // Use them only inside this plan, after matching the grid and pitch.
        let edges = page_margins_mm100_at(margins, 2)?;
        let [left, right, top, bottom] = edges.map(u32::from);
        let mut layout = page_layout_from_size_mm100((width, height));
        layout.source_margins = Some(edges.map(|v| hundredth_millimeters_to_css_px(u32::from(v))));
        let font = doc.default_font_size_mm100_candidate()?;
        let pitch = u32::from(font) + u32::from(read_be16_at(mark, 40)?);
        if read_be16_at(mark, 50)? != font || u32::from(read_be16_at(mark, 54)?) != pitch {
            return None;
        }
        Some(Self {
            layout,
            columns,
            left,
            top,
            body_width: width.checked_sub(left + right)?,
            body_height: height.checked_sub(top + bottom)?,
            gap: u32::from(read_be16_at(margins, 10)?),
            font,
            pitch,
        })
    }

    fn slot(
        &self,
        column: usize,
        row: usize,
        grid: u16,
        start: u16,
        end: u16,
    ) -> Option<RuledSlot> {
        let available = self
            .body_width
            .checked_sub(self.gap * (self.columns as u32 - 1))?
            / self.columns as u32;
        // Quarter-em grid. Require the saved extent to fit within one em of the body.
        let span = u32::from(grid) * u32::from(self.font) / 4;
        if grid == 0
            || start >= end
            || end > grid
            || span.abs_diff(available) > u32::from(self.font)
        {
            return None;
        }
        let top = self.pitch.checked_mul(row as u32)?;
        if top.checked_add(u32::from(self.font))? > self.body_height {
            return None;
        }
        let x = self.left + column as u32 * (available + self.gap);
        let at = |v: u16| available * u32::from(v) / u32::from(grid);
        let width = at(end) - at(start);
        (width > 0).then_some(RuledSlot {
            x: x + at(start),
            top: self.top + top,
            width,
            font: self.font,
        })
    }
}

pub(crate) fn ruled_page(doc: &Document, mode: WritingMode) -> Option<RuledPage> {
    if mode.is_vertical() {
        return None;
    }
    let sheet = Sheet::read(doc)?;
    let flow = doc.document_text_flow()?;
    let intervals = native_page_source_intervals(doc)?;
    let starts = column_starts(
        doc,
        &intervals,
        flow.source_span().unit_end(),
        sheet.columns,
    )?;
    let events = flow.events();
    let grid = events.iter().find_map(|e| e.table_row_header_fields(0))?[0];
    let runs = native_page_source_runs(doc)?;
    // A local edit can leave perfectly valid but stale layout records.
    // Require complete agreement with every non-newline source character.
    let source = events
        .iter()
        .filter(|e| e.kind() == DocumentTextFlowKind::Text)
        .flat_map(|event| event.text().chars())
        .filter(|c| *c != '\n');
    if !source.eq(runs.iter().flat_map(|(_, _, _, text)| text.chars())) {
        return None;
    }
    let mut slices = Vec::new();
    let mut ruled = vec![false; sheet.columns];
    let mut e = 0;
    for interval in &intervals {
        let i = interval.record_index;
        let column = starts.partition_point(|v| *v <= i) - 1;
        let row = i - starts[column];
        let count = events[e..].partition_point(|event| event.unit_start() < interval.unit_end);
        let in_table = check_row(&events[e..e + count], interval, grid, &starts)?;
        e += count;
        ruled[column] |= in_table;
        let slice_start = slices.len();
        let first_run = runs.partition_point(|(_, _, s, _)| s.unit_end() <= interval.unit_start);
        for (para, offset, span, text) in runs[first_run..]
            .iter()
            .take_while(|(_, _, s, _)| s.unit_start() < interval.unit_end)
        {
            let from = span.unit_start().max(interval.unit_start);
            let to = span.unit_end().min(interval.unit_end);
            if !in_table && slices.len() != slice_start {
                return None;
            }
            let (left, right) = if in_table {
                // A visible table run must immediately follow its own 12-word cell.
                let header = flow.record_at(from.checked_sub(12)?)?;
                if header.record_class() != Some(0x30)
                    || header.unit_end() != from
                    || span.unit_end() > interval.unit_end
                {
                    return None;
                }
                (header.raw_words()[4], header.raw_words()[5])
            } else {
                (0, grid)
            };
            let start = offset + char_offset_at_utf16_unit(text, from - span.unit_start())?;
            let end = offset + char_offset_at_utf16_unit(text, to - span.unit_start())?;
            let slot = sheet.slot(column, row, grid, left, right)?;
            slices.push(Slice {
                paragraph: *para,
                start,
                end,
                slot,
            });
        }
    }
    (e == events.len() && !slices.is_empty() && ruled.iter().all(|r| *r)).then_some(RuledPage {
        layout: sheet.layout,
        slices,
    })
}

fn column_starts(
    doc: &Document,
    intervals: &[ShanaiLanLineMarkInterval],
    content_end: usize,
    columns: usize,
) -> Option<Vec<usize>> {
    let line = raw_stream_bytes(doc, "/LineMark")?;
    if usize::from(read_be16_at(line, 16)?) != intervals.len()
        || usize::from(read_be16_at(line, 8)?) != intervals.len() + 1
    {
        return None;
    }
    let marks = page_mark_normalized_record_headers(raw_stream_bytes(doc, "/PageMark")?);
    let first = marks.first()?;
    if first.offset != 12 || first.index != 0 || first.flags != 0x10000 || first.line_start != 0 {
        return None;
    }
    if !matches!((columns, intervals.first()?.flag_word), (1, 3) | (4, 11)) {
        return None;
    }
    let split = (first.line_end as usize).checked_add(1)?;
    if split != usize::from(read_be16_at(line, 12)?) {
        return None;
    }
    let mut starts = vec![0];
    if columns == 1 {
        if split.checked_add(1)? != intervals.len()
            || intervals[split].delta() != 1
            || intervals[1..].iter().any(|r| {
                !(matches!(r.flag_word, 0 | 2) || r.flag_word == 3 && r.unit_start == content_end)
            })
        {
            return None;
        }
        return Some(starts);
    }

    // Two logical pages can share paper index zero. Require independent
    // evidence from the ranges, the boundary controls and the column starts.
    let second = marks.get(1)?;
    let extent = (second.line_end as usize).checked_add(1)?;
    if second.index != 0 || second.line_start as usize != split || split >= intervals.len() {
        return None;
    }
    let explicit = second.flags == 0x30000;
    // Saved ranges may include trailing slots. Do not invent lines to
    // fill them. Require the next paper to corroborate any excess.
    if !matches!(second.flags, 0x30000 | 0x30001)
        || extent.checked_sub(intervals.len())? > columns
        || (extent > intervals.len()
            && !marks
                .get(2)
                .is_some_and(|next| next.index == 1 && next.line_start as usize == extent))
    {
        return None;
    }
    if explicit
        && (split < 2
            || intervals[split - 2].flag_word != 11
            || intervals[split - 1].flag_word != 0x82
            || intervals[split].flag_word != 11)
    {
        return None;
    }
    for interval in intervals.iter().skip(1) {
        let i = interval.record_index;
        match interval.flag_word {
            0 | 2 | 0x42 => {}
            3 if interval.unit_start < content_end => starts.push(i),
            11 if explicit && i + 2 == split => {}
            0x82 if explicit && i + 1 == split && interval.delta() == 1 => {}
            11 if explicit && i == split => starts.push(i),
            _ => return None,
        }
    }
    if starts.len() != columns || starts[2] != split {
        return None;
    }
    Some(starts)
}

/// Validate all frames, including empty cells. A row ending (000e) and
/// a column advance (000b) are distinct from a logical page break (000c).
fn check_row(
    events: &[DocumentTextFlowEvent],
    interval: &ShanaiLanLineMarkInterval,
    grid: u16,
    starts: &[usize],
) -> Option<bool> {
    let i = interval.record_index;
    let mut in_table = false;
    let mut prev_end = 0;
    let mut closed = false;
    for event in events {
        if closed
            || (event.kind() != DocumentTextFlowKind::Text && event.unit_end() > interval.unit_end)
        {
            return None;
        }
        match event.kind() {
            DocumentTextFlowKind::Record => match event.record_class()? {
                0x10 if event.unit_start() == interval.unit_start => {
                    if let Some(fields) = event.table_row_header_fields(0) {
                        if fields[0] != grid {
                            return None;
                        }
                        in_table = true;
                    } else if starts.len() == 1
                        || !(matches!(
                            event.verified_row_words(),
                            Some([_, _, _, _, 0, 1, 6..=8, 0xffff, 0, _, _, _, _])
                        ) || event.raw_words() == [28, 16, 10, 0, 0xffff, 0, 10, 0, 16, 31])
                    {
                        return None;
                    }
                }
                0x20 if interval.flag_word == 11
                    && event.unit_start() == interval.unit_start
                    && starts.len() == 4
                    && interval.delta() == 13
                    && ((starts.contains(&i)
                        && event.raw_words()[4..] == [0, 1, 0, 0, 12, 0, 32, 31])
                        || (i + 2 == starts[2]
                            && event.raw_words()[4..] == [1, 0, 0, 0, 12, 0, 32, 31])) => {}
                0x30 if in_table => {
                    let [_, _, _, _, left, right, 255, 0 | 2, _, _, _, _] = event.raw_words()
                    else {
                        return None;
                    };
                    if *left < prev_end || left >= right || *right > grid {
                        return None;
                    }

                    prev_end = *right;
                }
                _ => return None,
            },
            DocumentTextFlowKind::Control => match event.code()? {
                14 if in_table && prev_end > 0 && event.unit_end() == interval.unit_end => {
                    closed = true
                }
                0x10 if !in_table && starts.len() == 4 && event.unit_end() == interval.unit_end => {
                }
                0x0c if interval.flag_word == 0x82 && starts.get(2) == Some(&(i + 1)) => {}
                11 if starts.len() > 1
                    && interval.flag_word == 0x42
                    && starts.contains(&(i + 1)) => {}
                _ => return None,
            },
            DocumentTextFlowKind::Text => {
                if in_table && prev_end == 0 {
                    return None;
                }
            }
            _ => return None,
        }
    }
    if matches!(interval.flag_word, 0x42 | 0x82)
        && !matches!(events, [event] if event.kind() == DocumentTextFlowKind::Control
            && matches!((interval.flag_word,event.code()), (0x42,Some(11)) | (0x82,Some(12))))
    {
        return None;
    }
    if in_table != closed {
        return None;
    }
    Some(in_table)
}
