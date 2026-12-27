//! Optional vertical refinements to an already validated set of page breaks.
//! A saved endpoint alone cannot tell us which intervening rows grew.
use super::*;
type Row = ShanaiLanLineMarkInterval;

#[derive(Clone, Copy, Default)]
pub(super) struct RowOffset {
    pub(super) anchor: u32,
    pub(super) text: u32,
    pub(super) font: Option<u16>,
}

struct Endpoint {
    first_font: u16,
    last_top: u32,
}

fn endpoint(
    doc: &Document,
    sheet: &Sheet,
    marks: &[PageMarkRecordHeader],
    j: usize,
) -> Option<Endpoint> {
    let at = marks.get(j)?.offset;
    let end = at.checked_add(84)?;
    if marks.get(j + 1).is_some_and(|m| m.offset != end) {
        return None;
    }
    let bytes = raw_stream_bytes(doc, "/PageMark")?.get(at..end)?;
    let first_font = read_be16_at(bytes, 20)?;
    let last_top = read_be32_at(bytes, 50)?;
    if first_font != read_be16_at(bytes, 26)?
        || read_be16_at(bytes, 38)? != sheet.font
        || u32::from(read_be16_at(bytes, 42)?) != sheet.pitch
        || last_top > sheet.body_height
    {
        return None;
    }
    Some(Endpoint {
        first_font,
        last_top,
    })
}

// The indexed grid can contain taller title lines. Treat the height as a
// candidate only when every page independently reaches its saved last row.
// Unknown scales or incomplete styles leave the ordinary page plan intact.
pub(super) fn indexed_grid(
    doc: &Document,
    sheet: &Sheet,
    rows: &[Row],
    marks: &[PageMarkRecordHeader],
    starts: &[usize],
) -> Option<(Vec<RowOffset>, borders::SheetRules)> {
    use rjtd_core::document_text::DocumentTextStyleTypedValue::{U8, U16};
    let resolver = crate::document_text_text_style::document_text_style_resolver(doc)?;
    let flow = doc.document_text_flow()?;
    let mut offsets = Vec::with_capacity(rows.len());
    let mut rules = borders::SheetRules {
        rows: Vec::with_capacity(rows.len()),
        gap: sheet.pitch.checked_sub(u32::from(sheet.font))?,
        profile: borders::RecordedRuleProfile::Indexed,
    };
    for (page, &start) in starts.iter().enumerate() {
        let stop = starts.get(page + 1).copied().unwrap_or(rows.len());
        let saved = endpoint(doc, sheet, marks, page)?;
        if marks[page].line_end as usize != stop - 1 || saved.first_font != sheet.font {
            return None;
        }
        let mut y = 0_u32;
        for row in rows.get(start..stop)? {
            let mut height = sheet.font;
            let mut header = None;
            for event in flow.events_overlapping(row.unit_start..row.unit_end) {
                if event.table_row_header_fields(0).is_some() {
                    header = Some(event.unit_start());
                }
                if event.kind() != DocumentTextFlowKind::Text {
                    continue;
                }
                for unit in event.unit_start()..event.unit_end() {
                    let value = |key| resolver.uniform_optional_value_in_range(unit, unit + 1, key);
                    let em = match value(2)? {
                        None | Some(U16(0)) => sheet.font,
                        Some(U16(n @ 1..=0xfffc)) => n,
                        _ => return None,
                    };
                    let scaled = match value(5)? {
                        None | Some(U8(0 | 100)) => em,
                        Some(U8(200)) => em.checked_mul(2)?,
                        _ => return None,
                    };
                    height = height.max(scaled);
                }
            }
            if y.checked_add(u32::from(height))? > sheet.body_height {
                return None;
            }
            offsets.push(RowOffset {
                anchor: y,
                text: y,
                font: None,
            });
            rules.rows.push(borders::RuleRow {
                page: page + 1,
                start: header?,
                end: row.unit_end,
                left: sheet.left,
                top: sheet.top.checked_add(y)?,
                width: sheet.body_width,
                height,
            });
            y = y.checked_add(u32::from(height) + rules.gap)?;
        }
        if offsets.last()?.text != saved.last_top {
            return None;
        }
    }
    Some((offsets, rules))
}

pub(super) fn row_offsets(
    doc: &Document,
    sheet: &Sheet,
    rows: &[Row],
    marks: &[PageMarkRecordHeader],
    starts: &[usize],
) -> Option<Vec<RowOffset>> {
    let flow = doc.document_text_flow()?;
    let mut offsets = vec![RowOffset::default(); rows.len()];
    let mut advances = vec![sheet.pitch; rows.len()];
    let mut headings = Vec::new();
    let mut extras = Vec::new();
    for (j, &start) in starts.iter().enumerate() {
        let stop = starts.get(j + 1).copied().unwrap_or(rows.len());
        let saved = endpoint(doc, sheet, marks, j);
        if sheet.columns == 2 {
            let first_heading = headings.len();
            for (i, row) in rows[start..stop].iter().enumerate() {
                for event in flow.events_overlapping(row.unit_start..row.unit_end) {
                    if let Some(id) = event.frame_anchor_id() {
                        // The single inline image replaces the em, keeping the line gap.
                        let height = pictures::panel_image_height(doc, id, row)?;
                        advances[start + i] =
                            sheet.pitch + height.checked_sub(u32::from(sheet.font))?;
                    } else if event.unit_start() == row.unit_start
                        && event.raw_words() == [28, 16, 13, 0, 0, 1, 6, 65535, 0, 13, 0, 16, 31]
                    {
                        headings.push(start + i);
                    }
                }
            }
            // The left separator is a row. The right panel additionally
            // declares the end position beyond its last empty row.
            let last = marks[j].line_end as usize;
            if last == stop - usize::from(j == 0)
                && let Some(saved) = saved
                && saved.first_font == sheet.font
                && let Some(extra) = common_extra(
                    &advances[start..last],
                    saved.last_top,
                    headings.len() - first_heading,
                    sheet.pitch,
                )
            {
                extras.push(extra);
            }
        } else if saved.is_none() && sheet.pitch.is_multiple_of(2) {
            for (i, row) in rows[start..stop].iter().enumerate() {
                if row.flag_word != 0x8002 {
                    continue;
                }
                let mut events = flow.events_overlapping(row.unit_start..row.unit_end);
                if events.next().is_some_and(|e| {
                    e.unit_start() == row.unit_start
                        && e.raw_words()
                            == [28, 16, 16, 0, 32, 4, 2, 0, 2, 0, 65535, 0, 16, 0, 16, 31]
                }) && events.any(|e| e.frame_anchor_id().is_some())
                {
                    advances[start + i] = sheet.pitch / 2;
                }
            }
        } else if let Some(saved) = saved
            && marks[j].line_end as usize == stop - 1
            && stop > start + 1
        {
            let expected = u32::try_from(stop - start - 1)
                .ok()?
                .checked_mul(sheet.pitch)?;
            let delta = saved.last_top.checked_sub(expected);
            if let Some(extra) = delta.filter(|&n| n > 0) {
                if u32::from(saved.first_font) == u32::from(sheet.font) + extra
                    && extra <= sheet.pitch
                {
                    advances[start] += extra;
                } else if saved.first_font == sheet.font
                    && let Some(row) = full_width_break(doc, sheet, &rows[start..stop], extra)
                {
                    // An anchor at the blocked row still uses the original
                    // line origin. Its text and all later lines clear the box.
                    offsets[start + row].text = extra;
                } else if saved.first_font == sheet.font
                    && let Some(lines) =
                        spacing::banner_lines(doc, sheet, &rows[start..stop], saved.last_top)
                {
                    for (i, line) in lines.into_iter().enumerate() {
                        advances[start + i] = line.advance;
                        offsets[start + i].font = Some(line.font);
                        if line.anchor_after_text {
                            offsets[start + i].anchor = line.advance;
                        }
                    }
                }
            }
        }
    }
    // Do not extrapolate from one panel or divide an unexplained residual.
    if let [a, b] = extras.as_slice()
        && a == b
    {
        let named = spacing::PanelStyles::read(doc, sheet).and_then(|s| s.line(sheet, 6, true));
        for i in headings {
            advances[i] += *a;
            if let Some((font, pitch)) = named
                && pitch == advances[i]
            {
                offsets[i].font = Some(font);
            }
        }
    }
    for (j, &start) in starts.iter().enumerate() {
        let stop = starts.get(j + 1).copied().unwrap_or(rows.len());
        let mut top = 0u32;
        for i in start..stop {
            offsets[i].anchor = top.checked_add(offsets[i].anchor)?;
            offsets[i].text = top.checked_add(offsets[i].text)?;
            top = offsets[i].text.checked_add(advances[i])?;
            if advances[i] > sheet.pitch
                && sheet.columns == 2
                && top - (sheet.pitch - u32::from(sheet.font)) > sheet.body_height
            {
                return None;
            }
        }
    }
    Some(offsets)
}

fn common_extra(advances: &[u32], saved: u32, count: usize, pitch: u32) -> Option<u32> {
    let total = advances.iter().try_fold(0u32, |a, b| a.checked_add(*b))?;
    let residual = saved.checked_sub(total)?;
    let count = u32::try_from(count).ok()?;
    let extra = residual.checked_div(count)?;
    (extra > 0 && extra <= pitch && extra * count == residual).then_some(extra)
}

fn full_width_break(doc: &Document, sheet: &Sheet, rows: &[Row], extra: u32) -> Option<usize> {
    let flow = doc.document_text_flow()?;
    let mut blocked = None;
    for (i, row) in rows.iter().enumerate() {
        for id in flow
            .events_overlapping(row.unit_start..row.unit_end)
            .filter_map(|e| e.frame_anchor_id())
        {
            let frame = frame_at(doc, id)?;
            if read_be16_at(frame.raw_bytes(), 8)? == 4
                || u32::from(frame.width()) < sheet.body_width
            {
                continue;
            }
            let y = u32::from(frame.y());
            let height = u32::from(frame.height());
            if blocked.is_some()
                || i + 1 == rows.len()
                || frame.x() != 0
                || u32::from(frame.width()) != sheet.body_width
                || read_be16_at(frame.raw_bytes(), 16)? != 1
                || read_be16_at(frame.raw_bytes(), 46)? != 1
                || !(u32::from(sheet.font)..=sheet.pitch).contains(&y)
                || !(height..=height + sheet.pitch).contains(&extra)
            {
                return None;
            }
            blocked = Some(i + 1);
        }
    }
    blocked
}

// A saved row has already been broken. Only narrow its available horizontal
// interval when it can still hold the text. Do not reflow source runs or cells.
pub(super) fn wrap_body(
    doc: &Document,
    sheet: &Sheet,
    anchors: &[FrameAnchor],
    pages: &mut [Vec<Slice>],
) {
    let mut bounds = BTreeMap::<usize, Vec<_>>::new();
    for a in anchors {
        let Some(frame) = frame_at(doc, a.id) else {
            continue;
        };
        let raw = frame.raw_bytes();
        if !matches!(read_be16_at(raw, 8), Some(1 | 2)) || read_be16_at(raw, 46) != Some(1) {
            continue;
        }
        let Some([x, y, w, h]) = sheet.frame_bounds(frame, a) else {
            continue;
        };
        let margin = u32::from(frame.corner_radius());
        if margin > w || w >= sheet.body_width {
            continue;
        }
        bounds.entry(a.page).or_default().push((
            x.saturating_sub(margin),
            x + w + margin,
            y,
            y + h,
        ));
    }
    for (page, mut rects) in bounds {
        rects.sort_unstable();
        for line in &mut pages[page - 1] {
            let slot = &mut line.slot;
            if slot.ruled {
                continue;
            }
            let y = slot.top;
            let bottom = y + u32::from(slot.font);
            let end = slot.x + slot.width;
            let mut start = slot.x;
            let mut best = (start, 0);
            for &(x, right, top, b) in &rects {
                if top >= bottom || y >= b || right <= start || x >= end {
                    continue;
                }
                if x.saturating_sub(start) > best.1 {
                    best = (start, x - start);
                }
                start = right;
            }
            if end.saturating_sub(start) > best.1 {
                best = (start, end - start);
            }
            if u64::from(best.1) * 2 >= (line.end - line.start) as u64 * u64::from(slot.font) {
                (slot.x, slot.width) = best;
            }
        }
    }
}

#[test]
fn recorded_headings_need_an_exact_bounded_remainder() {
    let steps = [100, 300, 100, 200];
    assert_eq!(common_extra(&steps, 750, 2, 100), Some(25));
    for (end, headings) in [(700, 2), (751, 2), (500, 1), (1000, 2), (720, 0)] {
        assert_eq!(common_extra(&steps, end, headings, 100), None);
    }
}
