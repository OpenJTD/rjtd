//! Whole-sheet grids have one physical row for several logical paragraphs.
mod tracked;
use super::*;

impl Sheet {
    pub(super) fn slot(
        &self,
        column: usize,
        top: u32,
        grid: u16,
        start: u16,
        end: u16,
    ) -> Option<RecordedSlot> {
        let available = self.column_width()?;
        // Without an explicit view grid, require a match to the nominal
        // quarter-em width within one em of the available column.
        let span = u32::from(grid) * u32::from(self.font) / 4;
        if grid == 0
            || start >= end
            || end > grid
            || self.view_grid.map_or_else(
                || span.abs_diff(available) > u32::from(self.font),
                |expected| grid != expected,
            )
        {
            return None;
        }
        if top.checked_add(u32::from(self.font))? > self.body_height {
            return None;
        }
        let x = self.left + column as u32 * (available + self.gap);
        let at = |v: u16| available * u32::from(v) / u32::from(grid);
        let width = at(end) - at(start);
        (width > 0).then_some(RecordedSlot {
            x: x + at(start),
            top: self.top + top,
            width,
            font: self.font,
            kind: SlotKind::Ruled,
            advance: None,
        })
    }
}

pub(super) fn project(doc: &Document, mut source: Sheet) -> Option<RecordedPages> {
    let flow = doc.document_text_flow()?;
    let intervals = native_page_source_intervals(doc)?;
    let events = flow.events();
    let grid = events.iter().find_map(|e| e.table_row_header_fields(0))?[0];
    let tracked = tracked::Grid::read(doc, &source, &intervals, grid);
    let starts = if tracked.is_some() {
        source.view_grid = Some(grid);
        vec![0]
    } else {
        column_starts(
            doc,
            &intervals,
            flow.source_span().unit_end(),
            source.columns,
        )?
    };
    let sheet = &source;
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
    let styles = spacing::PanelStyles::read(doc, sheet);
    let mut rules = (sheet.columns == 1 || styles.is_some()).then(|| borders::SheetRules {
        rows: Vec::new(),
        profile: if tracked.is_some() {
            borders::RecordedRuleProfile::Tracked
        } else if sheet.columns == 1 {
            borders::RecordedRuleProfile::Compact
        } else {
            borders::RecordedRuleProfile::Landscape
        },
        gap: sheet.pitch - u32::from(sheet.font),
    });
    let mut top = 0u32;
    let mut style = None;
    let mut slices = Vec::new();
    let mut ruled = vec![false; sheet.columns];
    let mut e = 0;
    for interval in &intervals {
        let i = interval.record_index;
        let column = starts.partition_point(|v| *v <= i) - 1;
        if i == starts[column] {
            top = 0;
            style = None;
        }
        let count = events[e..].partition_point(|event| event.unit_start() < interval.unit_end);
        let row_events = &events[e..e + count];
        let in_table = check_row(row_events, interval, grid, &starts, tracked.is_some())?;
        let header = row_events.first();
        if interval.flag_word & 2 != 0 || in_table {
            style = match header.and_then(|e| e.verified_row_words()) {
                Some([_, _, _, _, 0, 1, id @ 6..=8, 0xffff, 0, _, _, _, _]) => Some(*id),
                _ => None,
            };
        }
        let last = intervals
            .get(i + 1)
            .is_none_or(|next| next.flag_word & 2 != 0);
        let (font, mut advance) = style
            .and_then(|id| styles.as_ref()?.line(sheet, id, last))
            .unwrap_or((sheet.font, sheet.pitch));
        if interval.flag_word == 11 && header.is_some_and(|e| e.record_class() == Some(0x20)) {
            advance = 0;
        }
        let height = if let Some(t) = &tracked {
            let h = t.height(row_events, sheet.font)?;
            if top.checked_add(u32::from(h))? > sheet.body_height {
                return None;
            }
            advance = advance.checked_add(u32::from(h - sheet.font))?;
            h
        } else {
            sheet.font
        };
        e += count;
        ruled[column] |= in_table;
        if in_table && let Some(rules) = &mut rules {
            let width = sheet.column_width()?;
            rules.rows.push(borders::RuleRow {
                page: 1,
                height,
                start: interval.unit_start,
                end: interval.unit_end,
                left: sheet.left + column as u32 * (width + sheet.gap),
                width,
                top: sheet.top.checked_add(top)?,
            });
        }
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
            let (left, right, align) = if in_table {
                // A visible table run must immediately follow its own 12-word cell.
                let header = flow.record_at(from.checked_sub(12)?)?;
                if header.record_class() != Some(0x30)
                    || header.unit_end() != from
                    || span.unit_end() > interval.unit_end
                {
                    return None;
                }
                let mut align = header.raw_words()[6];
                if align == 255 && row_events.first()?.raw_words().get(4..7) == Some(&[0x24, 1, 1])
                {
                    align = 1;
                }
                (header.raw_words()[4], header.raw_words()[5], align)
            } else {
                (0, grid, 255)
            };
            let start = offset + char_offset_at_utf16_unit(text, from - span.unit_start())?;
            let end = offset + char_offset_at_utf16_unit(text, to - span.unit_start())?;
            let mut slot = sheet.slot(column, top, grid, left, right)?;
            slot.font = font;
            if top.checked_add(u32::from(font))? > sheet.body_height {
                return None;
            }
            let line = Slice {
                paragraph: *para,
                start,
                end,
                slot,
            };
            if let Some(t) = &tracked {
                slices.extend(t.place(doc, &line, height, align)?);
            } else {
                slices.push(line);
            }
        }
        top = top.checked_add(advance)?;
    }
    if let Some(t) = &tracked {
        // A tracked text grid must also agree with the independently
        // encoded openings and every vertical join before it is used.
        rules.as_ref()?.segments(1, flow, &t.resolver)?;
    }
    (e == events.len() && !slices.is_empty() && ruled.iter().all(|r| *r)).then_some(RecordedPages {
        layout: sheet.layout,
        rules: rules.map(borders::Rules::Sheets),
        pages: vec![slices],
        boxes: None,
        pictures: RecordedPictures::default(),
        figures: BTreeMap::new(),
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
    tracked: bool,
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
                    let prefix = if tracked && event.raw_words().get(4..7) == Some(&[0x24, 1, 1]) {
                        3
                    } else {
                        0
                    };
                    if let Some(fields) = event.table_row_header_fields(prefix) {
                        if fields[0] != grid {
                            return None;
                        }
                        in_table = true;
                    } else if tracked {
                        if !event.empty_row_header() {
                            return None;
                        }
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
                    let [_, _, _, _, left, right, align, 0 | 2, _, _, _, _] = event.raw_words()
                    else {
                        return None;
                    };
                    if !(*align == 255 || tracked && matches!(*align, 1 | 2))
                        || *left < prev_end
                        || left >= right
                        || *right > grid
                    {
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
