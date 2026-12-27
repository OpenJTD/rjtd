//! Paragraph pitch for the narrow profile with a centered page-wide banner.
//! If the saved endpoint does not account for that one obstruction, leave
//! the original fixed-pitch fallback untouched.
use super::*;
use rjtd_core::document_text::{DocumentTextStyleTypedValue, text_layout_style_offsets};
use rjtd_core::style_stream::StyleStreamRecordLayout;

type Row = ShanaiLanLineMarkInterval;

#[derive(Clone, Copy, Default)]
struct Paragraph {
    font: Option<u16>,
    spacing: Option<u16>,
}

impl Paragraph {
    fn read(event: &DocumentTextFlowEvent, styles: &BTreeMap<u16, u16>) -> Option<Self> {
        let mut p = Self::default();
        if event.record_class() != Some(16) {
            return Some(p);
        }
        let raw = event.verified_row_words()?;
        let mut items = raw.get(4..raw.len().checked_sub(6)?)?;
        while let [kind, count, rest @ ..] = items {
            let (values, next) = rest.split_at_checked(usize::from(*count))?;
            match (*kind, values) {
                (0, [id]) if p.font.is_none() => p.font = Some(*styles.get(id)?),
                (0x20, [9, a, 9, b])
                    if a == b && matches!(*a, 800 | 900 | 1100) && p.spacing.is_none() =>
                {
                    p.spacing = Some(*a)
                }
                (0x20, [9, 1100, 255, 0]) if p.spacing.is_none() => p.spacing = Some(1000),
                (0x24, [_]) | (0x26, [_, _, _, _, _]) | (0x8f, _) => {}
                _ => return None,
            }
            items = next;
        }
        items.is_empty().then_some(p)
    }
}

fn style_fonts(doc: &Document) -> Option<BTreeMap<u16, u16>> {
    let mut styles = doc
        .unknown_styles()
        .iter()
        .filter(|s| s.name() == Some(TEXT_LAYOUT_STYLE_PATH));
    let bytes = styles.next()?.payload();
    if styles.next().is_some() {
        return None;
    }
    let offsets = text_layout_style_offsets(bytes)?;
    let summary = summarize_style_stream(bytes);
    if summary.record_layout() != StyleStreamRecordLayout::SsmgSlots
        || offsets.len() != summary.records().len()
    {
        return None;
    }
    let mut fonts = BTreeMap::new();
    for (i, (offset, record)) in offsets.into_iter().zip(summary.records()).enumerate() {
        if offset != record.offset() || record.code() != 0x5555 {
            return None;
        }
        for sub in record.subrecords().iter().filter(|s| s.code() == 0x5004) {
            if let [0, 0, 0x41 | 0x47, 0, 0, hi, lo, ..] = sub.payload() {
                let font = u16::from_be_bytes([*hi, *lo]);
                if font == 0 || fonts.insert(u16::try_from(i + 1).ok()?, font).is_some() {
                    return None;
                }
            }
        }
    }
    Some(fonts)
}

pub(super) struct StyledLine {
    pub(super) advance: u32,
    pub(super) font: u16,
    pub(super) anchor_after_text: bool,
}

pub(super) fn banner_lines(
    doc: &Document,
    sheet: &Sheet,
    rows: &[Row],
    saved: u32,
) -> Option<Vec<StyledLine>> {
    let flow = doc.document_text_flow()?;
    let mut banner = None;
    for (i, row) in rows.iter().enumerate() {
        for id in flow
            .events_overlapping(row.unit_start..row.unit_end)
            .filter_map(|e| e.frame_anchor_id())
        {
            let f = frame_at(doc, id)?;
            if u32::from(f.width()) < sheet.body_width {
                continue;
            }
            let raw = f.raw_bytes();
            if read_be16_at(raw, 8)? != 1
                || read_be16_at(raw, 16)? != 2
                || read_be16_at(raw, 22)? != 1
                || f.x() != 0
                || read_be16_at(raw, 46)? != 1
                || hundredth_millimeters_to_css_px(u32::from(f.width())) > sheet.layout.width_px()
                || banner.replace((i, f)).is_some()
            {
                return None;
            }
        }
    }
    let (index, frame) = banner?;
    let fonts = style_fonts(doc)?;
    let resolver = crate::document_text_text_style::document_text_style_resolver(doc)?;
    let gap = sheet.pitch.checked_sub(u32::from(sheet.font))?;
    let mut attr = Paragraph::default();
    let mut total = 0u32;
    let mut previous_cell = None;
    let mut lines = Vec::<StyledLine>::with_capacity(rows.len());
    let mut styled = false;
    for (i, row) in rows.iter().enumerate() {
        let events = || flow.events_overlapping(row.unit_start..row.unit_end);
        if row.flag_word & 2 != 0 {
            attr = Paragraph::read(events().next()?, &fonts)?;
        }
        if i == index && u32::from(frame.y()).abs_diff(sheet.top.checked_add(total)?) > gap {
            return None;
        }
        let mut cell = None;
        let mut font = sheet.font;
        let mut has_text = false;
        let mut anchor_after_text = false;
        for e in events() {
            if let [28, 48, 12, 0, left, right, 255, mode, 12, 0, 48, 31] = e.raw_words()
                && cell.replace((*left, *right, *mode)).is_some()
            {
                return None;
            }
            if e.frame_anchor_id().is_some() && has_text {
                anchor_after_text = true;
            }
            if matches!(
                e.kind(),
                DocumentTextFlowKind::Text | DocumentTextFlowKind::Inline
            ) && !e.text().trim().is_empty()
            {
                has_text = true;
                for u in e.unit_start().max(row.unit_start)..e.unit_end().min(row.unit_end) {
                    if let Some(DocumentTextStyleTypedValue::U16(v)) =
                        resolver.style_at_unit(u)?.value(2)
                    {
                        font = font.max(v);
                    }
                }
            }
        }
        styled |= attr.font.is_some() && attr.spacing.is_some();
        let em = attr.font.unwrap_or(font).max(font);
        let ratio = u32::from(attr.spacing.unwrap_or(1000));
        let advance = ((u32::from(em) + gap) * ratio + 500) / 1000;
        if advance < u32::from(font) || advance > sheet.pitch * 2 {
            return None;
        }
        // A two-line cell can start with generated field text. Its continuation
        // carries the explicit font. Require identical row geometry, one cell
        // per row and the recorded 2 -> 0 transition before sharing the pitch.
        if let Some((left, right, 0)) = cell
            && previous_cell == Some((left, right, 2))
            && let (Some(a), Some(b)) = (
                flow.events_overlapping(rows[i - 1].unit_start..rows[i - 1].unit_end)
                    .next()?
                    .table_row_header_fields(3),
                events().next()?.table_row_header_fields(3),
            )
            && a == b
            && let Some(prev) = lines.last_mut()
            && prev.advance == sheet.pitch
            && advance > sheet.pitch
        {
            total = total.checked_add(advance - prev.advance)?;
            prev.advance = advance;
            prev.font = font;
        }
        previous_cell = cell;
        if i + 1 < rows.len() {
            total = total.checked_add(advance)?;
        }
        lines.push(StyledLine {
            advance,
            font,
            anchor_after_text,
        });
    }
    let extra = saved.checked_sub(total)?;
    let h = u32::from(frame.height());
    if !styled || index + 1 >= rows.len() || !(h..=h + sheet.pitch).contains(&extra) {
        return None;
    }
    lines[index].advance += extra;
    Some(lines)
}
