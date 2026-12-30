//! Older horizontal frames with a fixed half-cell grid. The values at
//! offsets 24 and 84 are line gap and tracking in this profile, not page
//! coordinates. Require a matching frame, directory entry and body anchor.
use super::*;
use crate::document_text_text_style::document_view_style_payload;
use rjtd_core::layout_mark::line_mark::LineMarkDeltas;

struct Grid {
    em: u32,
    pitch: u32,
    half: u32,
    columns: u32,
    font: u16,
}

impl Grid {
    fn read(record: &[u8], width: u32) -> Option<Self> {
        let (mut fields, tail) = Metrics::fields(record)?;
        if tail.len() != 100 {
            return None;
        }
        let (mut font, mut grid) = (None, None);
        while fields != [255, 255, 0, 0] {
            let code = read_be16_at(fields, 0)?;
            let (v, rest) = fields
                .get(4..)?
                .split_at_checked(usize::from(read_be16_at(fields, 2)?))?;
            fields = rest;
            match code {
                0x6004
                    if font.is_none()
                        && v.len() == 71
                        && v.starts_with(&[3, 0, 0xe7, 0, 0])
                        && v[19..23] == [0, 100, 0, 100] =>
                {
                    font = Some(v)
                }
                0x6009
                    if grid.is_none()
                        && v.len() == 41
                        && v.starts_with(&[255, 1])
                        && v[4..11] == [1, 0, 0, 1, 0, 0, 1] =>
                {
                    grid = Some(v)
                }
                0x6005 if v.starts_with(&[7, 0, 31]) => {}
                0x6007 if matches!(v, [3, 0, _, _]) => {}
                0x6008 if v == [16, 2] => {}
                _ => return None,
            }
        }
        let (f, g) = (font?, grid?);
        let em = u32::from(read_be16_at(f, 5)?);
        let tracking = u32::from(read_be16_at(f, 17)?);
        let columns = u32::from(read_be16_at(g, 11)?);
        let pitch = em + u32::from(read_be16_at(g, 2)?);
        // Quantize the half cell before doubling. The saved count must
        // fill the frame to within one half cell.
        let half = em.checked_mul(1024 + tracking)? / 2048;
        if tracking > 128 || half == 0 || columns < 2 || width / half != columns {
            return None;
        }
        Some(Self {
            em,
            pitch,
            half,
            columns,
            font: read_be16_at(f, 7)?,
        })
    }
}

// As in the later text-frame composer, 4/8 and 6/8 denote fractional
// leading candidates and mode 8 supplies an absolute pitch. Other modes
// cannot establish an origin for the following frame.
fn row_step(event: &DocumentTextFlowEvent, pitch: u32) -> Option<u32> {
    if event.empty_row_header() {
        return Some(pitch);
    }
    let words = event.verified_row_words()?;
    let mut fields = words.get(4..words.len().checked_sub(6)?)?;
    let mut step = None;
    while !fields.is_empty() {
        let [tag, count, rest @ ..] = fields else {
            return None;
        };
        let (v, next) = rest.split_at_checked(usize::from(*count))?;
        fields = next;
        if *tag != 0x20 {
            continue;
        }
        if step.is_some() {
            return None;
        }
        step = Some(match v {
            [n @ (4 | 6), 0, after, 0] if *after == 0 || n == after => pitch * u32::from(*n) / 8,
            [8, height, mode, other]
                if *height > 0
                    && ((*mode == 0 && *other == 0) || (*mode == 8 && height == other)) =>
            {
                u32::from(*height)
            }
            _ => return None,
        });
    }
    Some(step.unwrap_or(pitch))
}

enum Anchor {
    Frame(u16),
    Row { start: usize, end: usize },
}

fn anchor(doc: &Document, target: Anchor) -> Option<u32> {
    let line = raw_stream_bytes(doc, "/LineMark")?;
    let marks = LineMarkDeltas::short_header_0902(line)?;
    let page = raw_stream_bytes(doc, "/PageMark")?;
    if page.get(12..24)? != [0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0] {
        return None;
    }
    let boundary = read_be32_at(page, 24)?.checked_add(1)?;
    let count = marks.complete_count()?.checked_sub(1)?;
    if read_be32_at(line, 6)? != boundary
        || read_be32_at(page, 100)? != boundary
        || read_be32_at(line, 10)? as usize != count
        || !matches!(count.checked_sub(boundary as usize)?, 0 | 1)
        || !matches!(marks.record(count)?, (i16::MIN..=-1, 2 | 3))
        || marks.record(count.checked_sub(1)?)?
            != (1, if count == boundary as usize { 2 } else { 3 })
    {
        return None;
    }
    let pitch = u32::from(read_be16_at(page, 54)?);
    if pitch == 0
        || pitch != u32::from(read_be16_at(page, 50)?) + u32::from(read_be16_at(page, 40)?)
    {
        return None;
    }
    let flow = doc.document_text_flow()?;
    let mut height = 0u32;
    let mut at = None;
    let mut stop = None;
    for row in marks.intervals() {
        stop = Some((row.record_index + 1, row.unit_end));
        if row.record_index == boundary as usize {
            continue;
        }
        if row.flag_word & !0x8000 != if row.record_index == 0 { 3 } else { 2 } {
            return None;
        }
        if let Anchor::Row { start, end } = target
            && (row.unit_start, row.unit_end) == (start, end)
            && row.flag_word == 2
        {
            at = Some(height);
        }
        let mut leading = None;
        for e in flow.events_overlapping(row.unit_start..row.unit_end) {
            if e.record_class() == Some(16) && at.is_none() {
                if e.unit_start() < row.unit_start
                    || e.unit_end() > row.unit_end
                    || leading.is_some()
                {
                    return None;
                }
                leading = Some(row_step(e, pitch)?);
            }
            if let Anchor::Frame(id) = target
                && e.frame_anchor_id() == Some(id)
                && (row.flag_word & 0x8000 == 0
                    || e.unit_start() < row.unit_start
                    || e.unit_end() > row.unit_end
                    || at.replace(height).is_some())
            {
                return None;
            }
        }
        height = height.checked_add(leading.unwrap_or(pitch))?;
    }
    // The last virtual row adds one unit. Ignore unused capacity after
    // the first reset, never interpret its negative delta as a line.
    if stop? != (count, flow.source_span().unit_end().checked_add(1)?) {
        return None;
    }
    at
}

// The older frame profile also carries a reduced paragraph in the
// main stream. It can exceed the fallback column count while retaining
// a single physical line. Require the complete interval, line terminator,
// matching source-backed run and a unique size / tracking / inset tuple.
pub(crate) fn classic_paragraph(
    doc: &Document,
    layout: PageLayout,
    mode: WritingMode,
) -> Option<(usize, RecordedSlot)> {
    if mode.is_vertical()
        || !raw_stream_bytes(doc, "/LineMark")?.starts_with(&[9, 2])
        || doc.object_frame_records().is_empty()
        || raw_stream_bytes(doc, LAYOUT_BOX_PATH).is_none()
    {
        return None;
    }
    let flow = doc.document_text_flow()?;
    let mut found = flow.events().windows(2).filter_map(|pair| {
        let header = &pair[0];
        let text = &pair[1];
        if header.record_class() != Some(16)
            || text.kind() != DocumentTextFlowKind::Text
            || header.unit_end() != text.unit_start()
        {
            return None;
        }
        let raw = header.verified_row_words()?;
        let fields = raw.get(4..raw.len().checked_sub(6)?)?;
        let [
            1,
            1,
            em,
            2,
            3,
            0,
            tracking,
            0,
            0x20,
            4,
            6,
            0,
            0,
            0,
            0x26,
            5,
            1,
            _,
            0,
            first,
            _,
        ] = fields
        else {
            return None;
        };
        Some((header.unit_start(), text, *em, *tracking, *first))
    });
    let (start, event, em, tracking, first) = found.next()?;
    let text = event.text().strip_suffix('\n')?;
    if found.next().is_some()
        || !JapaneseSpacing::supports(text)
        || !text.chars().all(|c| JapaneseSpacing::half_cells(c) == 2)
        || em == 0
        || tracking > 256
        || tracking % 2 != 0
    {
        return None;
    }
    let mut sources = doc
        .blocks()
        .iter()
        .filter_map(|b| {
            if let Block::Paragraph(p) = b {
                Some(p)
            } else {
                None
            }
        })
        .enumerate()
        .filter_map(|(i, p)| {
            let [Inline::Text(run)] = p.inlines() else {
                return None;
            };
            let span = run.source_span()?;
            (span.unit_start() == event.unit_start()
                && span.unit_end().checked_add(1) == Some(event.unit_end())
                && run.text() == text)
                .then_some(i)
        });
    let index = sources.next()?;
    if sources.next().is_some() {
        return None;
    }
    let page = raw_stream_bytes(doc, "/PageMark")?;
    let view = document_view_style_payload(doc, 0x1002)?;
    if !view.starts_with(&[0, 0x78]) || em >= read_be16_at(page, 50)? {
        return None;
    }
    let [left, right, top, bottom] = page_margins_mm100_at(view, 2)?.map(u32::from);
    let y = anchor(
        doc,
        Anchor::Row {
            start,
            end: event.unit_end(),
        },
    )?;
    let top = top
        .checked_add(y)?
        .checked_add(u32::from(read_be16_at(page, 40)?))?;
    let x = left + u32::from(first);
    // This is a spacing estimate for the paired 0001/0002 header,
    // independent of character style property 2 and the page font.
    let spacing = JapaneseSpacing::marked(tracking / 2)?;
    let width = spacing.width_mm100(text, em)?;
    if x.checked_add(width)?.checked_add(right)?
        > css_px_to_hundredth_millimeters(layout.width_px())
        || top.checked_add(u32::from(em) + bottom)?
            > css_px_to_hundredth_millimeters(layout.height_px())
    {
        return None;
    }
    Some((index, RecordedSlot::spaced(x, top, width, em, spacing)))
}

pub(in crate::document_text::layout_box) fn classic_body(
    doc: &Document,
    layout: PageLayout,
    bytes: &[u8],
    blocks: &[LayoutBoxTextBlock],
    records: &[LayoutBoxRecordCandidate],
) -> Option<Vec<LayoutBoxTextSlot>> {
    let mut candidates = blocks.iter().filter(|b| {
        b.fragments
            .iter()
            .any(|f| layout_box_text_role(b, &f.text) == "body")
    });
    let block = candidates.next()?;
    let [fragment] = block.fragments.as_slice() else {
        return None;
    };
    if candidates.next().is_some()
        || fragment.source_span.byte_start() != block.payload_start
        || fragment.source_span.byte_end() != block.payload_end
        || block.payload_end - block.payload_start != block.declared_unit_count.checked_mul(2)?
    {
        return None;
    }
    let mut units = bytes
        .get(block.payload_start..block.payload_end)?
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_be_bytes);
    if !fragment
        .text
        .encode_utf16()
        .all(|n| units.next() == Some(n))
        || !units.all(|n| char::from_u32(u32::from(n)).is_some_and(char::is_whitespace))
    {
        return None;
    }
    let i = block.index;
    let frames = layout_box_frame_records(doc, blocks.len(), records.len())?;
    let frame = *frames.get(i)?;
    let (id, span) = layout_box_text_spans(bytes, frames.len())?
        .into_iter()
        .nth(i)?;
    let span = span?;
    let raw = frame.raw_bytes();
    if frame.object_id() != id
        || frame.x() != 0
        || read_be16_at(raw, 16)? != 1
        || read_be16_at(raw, 22)? != 1
        || [26, 30, 34, 38]
            .into_iter()
            .any(|p| read_be16_at(raw, p) != Some(0))
        || span.byte_start() != block.payload_start
        || span.byte_end() != block.payload_end
    {
        return None;
    }
    let width = u32::from(frame.width());
    let record = records.get(i)?;
    let props = raw_stream_bytes(doc, LAYOUT_BOX_PATH)?;
    let grid = Grid::read(props.get(record.byte_start..record.byte_end)?, width)?;
    let font = doc.source_font(grid.font)?;
    let family = font.frame_family(doc)?;
    let face = font.japanese_face()?;
    if face == JapaneseFace::ProportionalGothic {
        return None;
    }
    let step = 2 * grid.half;
    let tracking = (step.checked_sub(grid.em)? * 1024 + grid.em / 2) / grid.em;
    let spacing = JapaneseSpacing::new(face, tracking.try_into().ok()?)?;
    let view = document_view_style_payload(doc, 0x1002)?;
    if !view.starts_with(&[0, 0x78]) {
        return None;
    }
    let [left, right, top, bottom] = page_margins_mm100_at(view, 2)?.map(u32::from);
    let paper = css_px_to_hundredth_millimeters(layout.width_px());
    let x = left + paper.checked_sub(left + right + width)? / 2;
    let y = top
        .checked_add(anchor(doc, Anchor::Frame(id))?)?
        .checked_add(u32::from(frame.y()))?;
    if y.checked_add(u32::from(frame.height()) + bottom)?
        > css_px_to_hundredth_millimeters(layout.height_px())
    {
        return None;
    }
    let mut slots = Vec::new();
    let mut unit = span.unit_start();
    let mut dy = 0u32;
    for paragraph in fragment.text.split('\n') {
        let mut text = paragraph;
        if text.is_empty() {
            dy = dy.checked_add(grid.pitch)?;
        }
        while !text.is_empty() {
            // This grid has an explicit raw half-cell limit. It permits
            // small kana at the beginning of a continued row.
            let mut used = 0;
            let mut end = 0;
            for c in text.chars() {
                used += JapaneseSpacing::half_cells(c);
                if used > grid.columns {
                    break;
                }
                end += c.len_utf8();
            }
            let (part, rest) = text.split_at(end);
            if !JapaneseSpacing::supports(part)
                || dy.checked_add(grid.em)? > u32::from(frame.height())
            {
                return None;
            }
            let next = unit.checked_add(part.encode_utf16().count())?;
            if !part.trim().is_empty() {
                let px = hundredth_millimeters_to_css_px;
                slots.push(LayoutBoxTextSlot {
                    role: "body",
                    text: part.to_owned(),
                    x: px(x),
                    y: px(y + dy),
                    font_size: px(grid.em),
                    line_height: px(grid.pitch),
                    source_span: text_source_span_from_document_text_units(unit, next),
                    block_index: i,
                    layout_record_index: Some(i),
                    layout_record_byte_range: Some((record.byte_start, record.byte_end)),
                    layout_x_pt: None,
                    layout_y_pt: None,
                    layout_width_pt: None,
                    inferred_origin_pt: None,
                    placement_basis: "frame-line-mark-grid-candidate",
                    frame_source: None,
                    font: Some(family.clone()),
                    spacing: Some(spacing),
                });
            }
            unit = next;
            dy = dy.checked_add(grid.pitch)?;
            text = rest;
        }
        unit += 1;
    }
    (!slots.is_empty()).then_some(slots)
}
