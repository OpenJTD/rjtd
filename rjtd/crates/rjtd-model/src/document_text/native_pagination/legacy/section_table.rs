//! Named horizontal body with one applied page style, an optional page
//! break and a trailing grid. The terminating section row and
//! the virtual line are not text. Never use the summary count to paginate.
use super::*;
mod single;

type Row = ShanaiLanLineMarkInterval;

fn sheet(
    doc: &Document,
    style: u16,
    rows: usize,
    split: usize,
) -> Option<(Sheet, Option<single::Rhythm>)> {
    let styles = spacing::style_records(doc, PAGE_LAYOUT_STYLE_PATH)?;
    let record = styles.get(&style)?;
    let unique = |code| {
        let mut records = record.subrecords().iter().filter(|s| s.code() == code);
        let payload = records.next()?.payload();
        records.next().is_none().then_some(payload)
    };
    let [0, 0, 0xc1, 0, 0, hi, lo, ..] = unique(0x4006)? else {
        return None;
    };
    let font = u16::from_be_bytes([*hi, *lo]);
    // The applied style must provide its own size and margins. View
    // defaults cannot establish the placement of a section.
    let size = unique(PAGE_LAYOUT_STYLE_PAGE_SIZE_SUBRECORD_CODE)?;
    let (width, height) = page_size_mm100_from_encoded_shift8(
        read_be32_at(size, PAGE_LAYOUT_STYLE_PAGE_SIZE_WIDTH_OFFSET)?,
        read_be32_at(size, PAGE_LAYOUT_STYLE_PAGE_SIZE_HEIGHT_OFFSET)?,
    )?;
    unique(0x4002)?;
    let edges = doc.page_margins_mm100_candidate()?;
    let [left, right, top, bottom] = edges.map(u32::from);
    let body_height = height.checked_sub(top + bottom)?;
    let mark = raw_stream_bytes(doc, "/PageMark")?;
    let marks = page_mark_normalized_record_headers(mark);
    let [a, b, next, ..] = marks.as_slice() else {
        return None;
    };
    // The next saved pitch also covers an empty paragraph on a single
    // page. The opening style itself does not consume a line.
    let pitch = u32::from(read_be16_at(mark, b.offset + 20)?);
    if styles.len() != 1
        || doc.page_size_mm100_candidate()? != (width, height)
        || font == 0
        || pitch < u32::from(font)
        || pitch > 2 * u32::from(font)
    {
        return None;
    }
    let rhythm = if rows == split {
        Some(single::Rhythm::read(
            mark,
            &marks,
            rows,
            font,
            unique(0x400a)?,
        )?)
    } else {
        if (a.offset, a.index, a.flags, a.line_start) != (12, 0, 0x10100, 0)
            || (b.offset, b.index, b.flags) != (96, 1, 0x50100)
            || (next.offset, next.index, next.flags) != (180, 2, 0x10000)
            || a.line_end.checked_add(1)? as usize != split
            || b.line_start as usize != split
            || b.line_end.checked_add(1)? as usize != rows
            || next.line_start as usize != rows
        {
            return None;
        }
        for (m, steps) in [
            (a, split.checked_sub(2)?),
            (b, rows.checked_sub(split + 1)?),
        ] {
            let last = pitch.checked_mul(steps.try_into().ok()?)?;
            if read_be16_at(mark, m.offset + 38)? != font
                || read_be32_at(mark, m.offset + 50)? != last
                || last > body_height
            {
                return None;
            }
        }
        None
    };
    let mut layout = page_layout_from_size_mm100((width, height));
    layout.source_margins = Some(edges.map(|v| hundredth_millimeters_to_css_px(u32::from(v))));
    Some((
        Sheet {
            paper_width: width,
            layout,
            middle: None,
            columns: 1,
            left,
            top,
            body_width: width.checked_sub(left + right)?,
            body_height,
            gap: 0,
            font,
            pitch,
            view_grid: None,
        },
        rhythm,
    ))
}

fn plain(header: &DocumentTextFlowEvent) -> bool {
    header
        .verified_row_words()
        .is_some_and(|w| w.len() == 20 && w[4..14] == [23, 1, 0, 38, 5, 1, 0, 0, 0, 0])
}

// These rows have a single text run per occupied cell. Check each
// visible run against its actual source span, including after edits.
fn place(
    out: &mut Vec<Slice>,
    runs: &mut std::slice::Iter<'_, NativeSourceTextRun<'_>>,
    event: &DocumentTextFlowEvent,
    slot: RecordedSlot,
) -> Option<()> {
    let text = event.text().strip_suffix('\n').unwrap_or(event.text());
    if event.kind() != DocumentTextFlowKind::Text || text.chars().any(char::is_control) {
        return None;
    }
    if !text.is_empty() {
        let (paragraph, start, span, bound) = runs.next()?;
        if text != *bound
            || span.unit_start() != event.unit_start()
            || span.unit_end() != event.unit_start() + text.encode_utf16().count()
        {
            return None;
        }
        out.push(Slice {
            paragraph: *paragraph,
            start: *start,
            end: start + text.chars().count(),
            slot,
        });
    }
    Some(())
}

fn events(flow: &DocumentTextFlow, row: Row) -> Option<&[DocumentTextFlowEvent]> {
    let all = flow.events();
    let start = all.partition_point(|e| e.unit_start() < row.unit_start);
    let end = all.partition_point(|e| e.unit_end() <= row.unit_end);
    let part = all.get(start..end)?;
    (part.first()?.unit_start() == row.unit_start && part.last()?.unit_end() == row.unit_end)
        .then_some(part)
}

pub(super) fn leading_blank(flow: &DocumentTextFlow, rows: &[Row], missing: usize) -> bool {
    let [apply, blank, ..] = rows else {
        return false;
    };
    apply.flag_word == 11
        && blank.flag_word == 2
        && blank.delta() == missing
        && matches!(events(flow, *blank), Some([header, lf]) if plain(header) && lf.text()=="\n")
}

fn grid_row(
    rest: &[DocumentTextFlowEvent],
    fields: &[u16],
    lead: bool,
    mut emit: impl FnMut(&DocumentTextFlowEvent, u16, u16) -> Option<()>,
) -> Option<()> {
    let extent = fields[0];
    let [cells @ .., tail] = rest else {
        return None;
    };
    if tail.kind() != DocumentTextFlowKind::Control || tail.code() != Some(14) {
        return None;
    }
    // Reuse the ruled grid walk to check every opening against
    // a 0030 cell, including the trailing unoccupied one. Only
    // the observed row states are admitted for text placement here.
    let spans = cells.iter().filter_map(|e| match e.raw_words() {
        [28, 48, 12, 0, a, b, _, 0, 12, 0, 48, 31] => Some((*a, *b)),
        _ => None,
    });
    borders::walk(
        extent,
        0,
        &fields[3..],
        spans,
        borders::RecordedRuleProfile::Compact,
        |_, state, _, _| matches!(state, 0 | 8 | 0x13 | 0x1b).then_some(()),
    )?;
    let mut cells = cells.iter();
    loop {
        let h = cells.next()?;
        let [28, 48, 12, 0, a, b, kind, 0, 12, 0, 48, 31] = h.raw_words() else {
            return None;
        };
        if *kind == 255 && *b == extent && cells.len() == usize::from(lead) {
            if !lead {
                break;
            }
        } else if *kind != 0 || lead {
            return None;
        }
        // A cell may be structurally present with no intervening text.
        // Its opening was checked by the same walk as the occupied ones.
        if !lead && cells.as_slice().first()?.record_class() == Some(0x30) {
            continue;
        }
        emit(cells.next()?, *a, *b)?;
        if lead {
            break;
        }
    }
    Some(())
}

pub(super) fn project(doc: &Document) -> Option<RecordedPages> {
    let flow = doc.document_text_flow()?;
    let line = raw_stream_bytes(doc, "/LineMark")?;
    let (rows, split) = paired::marked_rows(line, flow)?;
    if split < 3
        || (split != rows.len() && (rows.len() < split + 3 || rows[split - 1].flag_word != 0x82))
        || rows[0].flag_word != 11
        || rows.last()?.flag_word != 10
    {
        return None;
    }
    let [apply, lf] = events(flow, rows[0])? else {
        return None;
    };
    let [reset, end] = events(flow, *rows.last()?)? else {
        return None;
    };
    let style = section_style_number(apply)?;
    if style == 0
        || lf.text() != "\n"
        || end.text() != "\n"
        || reset.raw_words() != [28, 32, 12, 0, 16, 0, 0, 0, 12, 0, 32, 31]
    {
        return None;
    }
    let (sheet, rhythm) = sheet(doc, style, rows.len(), split)?;
    if let Some(rhythm) = rhythm {
        return rhythm.project(doc, &sheet, &rows[1..rows.len() - 1]);
    }
    let [before, hard] = events(flow, rows[split - 1])? else {
        return None;
    };
    if !plain(before)
        || hard.kind() != DocumentTextFlowKind::Control
        || hard.code() != Some(DOCUMENT_TEXT_PAGE_BREAK_CONTROL)
    {
        return None;
    }
    let runs = native_page_source_runs(doc)?;
    let mut runs = runs.iter();
    let mut pages = vec![Vec::new(), Vec::new()];
    let mut grid = None;
    let mut data_rows = 0;
    let mut cells = Some(SectionCells::default());
    for (page, range) in [(0, 1..split - 1), (1, split..rows.len() - 1)] {
        for (local, row) in rows[range].iter().enumerate() {
            if row.flag_word != if page == 1 && local == 0 { 3 } else { 2 } {
                return None;
            }
            let y = sheet.pitch.checked_mul(local.try_into().ok()?)?;
            let (header, rest) = events(flow, *row)?.split_first()?;
            let out = &mut pages[page];
            if grid.is_none() && plain(header) {
                let [text] = rest else { return None };
                if !text.text().ends_with('\n') {
                    return None;
                }
                let width = sheet.column_width()?;
                let slot = RecordedSlot {
                    x: sheet.left,
                    top: sheet.top + y,
                    width,
                    font: sheet.font,
                    kind: SlotKind::Flow,
                    advance: None,
                };
                place(out, &mut runs, text, slot)?;
                continue;
            }
            // 0002 precedes 008f. The transition also carries the
            // paragraph properties. A final unoccupied cell closes each row.
            let lead = grid.is_none();
            let words = header.verified_row_words()?;
            let fields = header.table_row_header_fields(if lead { 15 } else { 5 })?;
            let extent = fields[0];
            if page != 1
                || fields[1..3] != [0, 0]
                || words[4..9] != [2, 3, 0, extent / 2, 0]
                || (lead && words[9..19] != before.raw_words()[4..14])
                || grid.replace(extent).is_some_and(|old| old != extent)
            {
                return None;
            }
            grid_row(rest, fields, lead, |event, a, b| {
                // Applied sections already supply the line top and em.
                // The legacy ruled-sheet descender estimate does not apply.
                let mut slot = sheet.slot(0, y, extent, a, b)?;
                slot.kind = SlotKind::SectionRow;
                place(out, &mut runs, event, slot)
            })?;
            if !lead {
                cells = cells.and_then(|c| c.row(&sheet, rest, extent, y, sheet.pitch));
                data_rows += 1;
            }
        }
    }
    if runs.next().is_some() || data_rows == 0 || pages.iter().any(Vec::is_empty) {
        return None;
    }
    Some(RecordedPages {
        boxes: None,
        pictures: RecordedPictures::default(),
        figures: Default::default(),
        rules: cells.and_then(|c| c.finish(1)),
        layout: sheet.layout,
        pages,
    })
}

// A section grid has no painted rules. Its validated 0030 openings
// exclude one grid unit on each side. Use the center of those gutters,
// including for empty cells, without turning them into visible strokes.
#[derive(Default)]
struct SectionCells {
    cells: Vec<RecordedTableCell>,
    rows: usize,
    spans: Vec<(u16, u16)>,
    strokes: Vec<borders::RuleRow>,
}

impl SectionCells {
    fn row(
        mut self,
        sheet: &Sheet,
        rest: &[DocumentTextFlowEvent],
        extent: u16,
        y: u32,
        pitch: u32,
    ) -> Option<Self> {
        let first = self.cells.len();
        let mut col = 0;
        let mut next = 2;
        let mut events = rest.iter().peekable();
        while let Some(header) = events.next() {
            let [28, 48, 12, 0, a, b, kind, 0, 12, 0, 48, 31] = header.raw_words() else {
                return None;
            };
            if *kind == 255 {
                return (col > 0
                    && col == self.spans.len()
                    && *a == next
                    && *b == extent
                    && events.len() == 1
                    && events.next()?.code() == Some(14))
                .then(|| {
                    self.rows += 1;
                    self
                });
            }
            if *a != next || a >= b || *kind != 0 {
                return None;
            }
            if first == 0 {
                self.spans.push((*a, *b));
            } else if self.spans.get(col) != Some(&(*a, *b)) {
                return None;
            }
            next = b.checked_add(2)?;
            let slot = sheet.slot(0, y, extent, a.checked_sub(1)?, b.checked_add(1)?)?;
            let text = if events.peek()?.kind() == DocumentTextFlowKind::Text {
                events.next()?.text()
            } else {
                ""
            };
            self.cells.push(RecordedTableCell {
                table_index: 0,
                row_index: self.rows,
                column_index: col,
                bounds: [slot.x, slot.top, slot.width, pitch].map(hundredth_millimeters_to_css_px),
                header_units: vec![header.unit_start()],
                text: text.to_owned(),
            });
            col += 1;
        }
        None
    }

    fn finish(self, page: usize) -> Option<borders::Rules> {
        (self.rows > 0).then_some(borders::Rules::Section {
            page,
            cells: self.cells,
            strokes: (self.strokes.len() == self.rows + 1).then_some(borders::SheetRules {
                rows: self.strokes,
                profile: borders::RecordedRuleProfile::Section,
                gap: 0,
            }),
        })
    }
}
