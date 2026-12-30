//! Indexed horizontal reports can retain layout records only for a prefix.
//! Validate the saved lines against the text before reflowing later rows.
//! The saved logical count is a veto, never a target for splitting text.
mod lines;
mod rows;
mod rules;
use rules::Placement;
pub(super) use rules::ReportRules;
mod saved;

use super::*;
use lines::{Line, Typesetter};
use rows::{Body, Row};
use saved::Prefix;

fn sheet(doc: &Document) -> Option<Sheet> {
    let view = document_view_style_payload(doc, 0x1001)?;
    let margins = document_view_style_payload(doc, 0x1002)?;
    let grid = document_view_style_payload(doc, 0x100b)?;
    let cap = document_view_style_payload(doc, 0x100d)?;
    if view.len() != 259
        || !view.starts_with(&[0x40, 8, 4, 1, 0])
        || !margins.starts_with(&[0, 0xf9, 1])
        || !matches!((margins.len(), *margins.get(13)?), (35, 0x40) | (39, 0x41))
        || !matches!(
            grid,
            [0xc3, 1, _, _, 1, 0, _, 0x40, 0, 6, 1, 0, 0, _, _]
                | [0x83, 1, _, _, 0, _, 0x40, 0, 6, 1, 0, 0, _, _]
        )
        || !matches!(cap, [2, 0, _] | [3, 0, 0, _])
    {
        return None;
    }
    let style = doc
        .unknown_styles()
        .iter()
        .find(|s| s.name() == Some(rjtd_core::style_stream::DOCUMENT_VIEW_STYLES_PATH))?;
    let size = modern_document_view_size_mm100(style.payload())?;
    let edges = page_margins_mm100_at(margins, 3)?;
    let [left, right, top, bottom] = edges.map(u32::from);
    let body_width = size.0.checked_sub(left + right)?;
    let body_height = size.1.checked_sub(top + bottom)?;
    let font = doc.default_font_size_mm100_candidate()?;
    let pitch = u32::from(font) + u32::from(read_be16_at(grid, 2)?);
    if size.0 >= size.1
        || font == 0
        || body_width < u32::from(font)
        || body_height < pitch
        || body_height / pitch != u32::from(*cap.last()?)
    {
        return None;
    }
    let mut layout = page_layout_from_size_mm100(size);
    layout.source_margins = Some(edges.map(|n| hundredth_millimeters_to_css_px(u32::from(n))));
    Some(Sheet {
        paper_width: size.0,
        layout,
        middle: None,
        columns: 1,
        left,
        top,
        body_width,
        body_height,
        gap: 0,
        font,
        pitch,
        view_grid: None,
    })
}

pub(super) fn project(doc: &Document) -> Option<RecordedPages> {
    let sheet = sheet(doc)?;
    let count = doc.metadata().saved_logical_page_count_candidate()? as usize;
    let body = Body::read(doc)?;
    let saved = Prefix::read(
        raw_stream_bytes(doc, "/LineMark")?,
        raw_stream_bytes(doc, "/PageMark")?,
        raw_stream_bytes(doc, "/PaperMark")?,
        &body.bytes,
        &sheet,
    )?;
    let typesetter = Typesetter {
        sheet: &sheet,
        runs: &body.runs,
        resolver: document_text_style_resolver(doc)?,
    };
    let mut rows = body.rows.iter().peekable();
    let mut pages = Vec::new();
    let mut placed = Placement::default();
    for frame in &saved.pages {
        let mut lines = Vec::new();
        for r in &saved.lines[frame.first..=frame.last] {
            let row = *rows.peek()?;
            if row.section.is_some() && r.record_index != frame.first {
                return None;
            }
            let mut line = typesetter.lines(row, r.unit_start..r.unit_end, SlotKind::SavedRow)?;
            if line.len() != 1 {
                return None;
            }
            lines.push(line.pop()?);
            if r.unit_end == row.end {
                rows.next();
            }
        }
        pages.push(saved_page(
            &sheet,
            frame,
            lines,
            pages.len() + 1,
            &mut placed,
        )?);
    }
    if rows.peek()?.start != saved.lines.last()?.unit_end {
        return None;
    }
    let mut page = Vec::new();
    let mut top = 0u32;
    for row in rows {
        // A section switch takes effect before the first printable row.
        if row.section.is_some() {
            if row.hard
                || !typesetter
                    .lines(row, row.start..row.end, SlotKind::ReflowedRow)?
                    .first()?
                    .slices
                    .is_empty()
            {
                return None;
            }
            if top != 0 {
                pages.push(std::mem::take(&mut page));
                top = 0;
            }
            continue;
        }
        for line in typesetter.lines(row, row.start..row.end, SlotKind::ReflowedRow)? {
            let step = line.pitch;
            // The last line needs room for the glyph, not its trailing gap.
            if top + line.height.min(step) > sheet.body_height {
                pages.push(std::mem::take(&mut page));
                top = 0;
            }
            line.place(&mut page, &sheet, top, step, pages.len() + 1, &mut placed)?;
            top += step;
        }
        if row.hard {
            pages.push(std::mem::take(&mut page));
            top = 0;
        }
    }
    if top != 0 {
        pages.push(page);
    }
    if pages.len() != count {
        return None;
    }
    let mut anchors = placed.anchors;
    let rules = ReportRules::read(&body, &sheet, placed.rows);
    let boxes = recorded_box_text(doc, sheet.layout, &anchors).map(|b| {
        anchors.extend(b.children);
        b.pages
    });
    Some(RecordedPages {
        pages,
        layout: sheet.layout,
        boxes,
        pictures: RecordedPictures::collect(doc, &sheet, &anchors),
        figures: figures::collect(doc, &sheet, &anchors).unwrap_or_default(),
        rules: Some(borders::Rules::Reports(rules)),
    })
}

// Only the endpoint positions are recorded. Divide the intervening space
// in proportion to the paragraph pitches, retaining all saved line breaks.
fn saved_page(
    sheet: &Sheet,
    frame: &saved::SavedPage,
    lines: Vec<Line>,
    number: usize,
    placed: &mut Placement,
) -> Option<Vec<Slice>> {
    let n = lines.len().checked_sub(1)?;
    let total = lines[..n].iter().map(|l| u64::from(l.pitch)).sum::<u64>();
    if total == 0 {
        return None;
    }
    let mut position = 0u64;
    let mut top = frame.top;
    let mut page = Vec::new();
    for (i, line) in lines.into_iter().enumerate() {
        position += u64::from(line.pitch);
        let step = if i == n {
            line.pitch
        } else {
            let distance = position * u64::from(frame.bottom - frame.top) / total;
            (frame.top + u32::try_from(distance).ok()?).checked_sub(top)?
        };
        line.place(&mut page, sheet, top, step, number, placed)?;
        top += step;
    }
    Some(page)
}
