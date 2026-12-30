//! Candidates for paragraph pitch. Each must reproduce the saved endpoint
//! before it can displace the fixed-pitch fallback.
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

pub(super) fn indexed_styles(
    doc: &Document,
) -> Option<BTreeMap<u16, rjtd_core::style_stream::StyleStreamRecordSummary>> {
    style_records(doc, TEXT_LAYOUT_STYLE_PATH)
}

pub(super) fn style_records(
    doc: &Document,
    path: &str,
) -> Option<BTreeMap<u16, rjtd_core::style_stream::StyleStreamRecordSummary>> {
    let mut styles = doc
        .unknown_styles()
        .iter()
        .filter(|s| s.name() == Some(path));
    let bytes = styles.next()?.payload();
    if styles.next().is_some() {
        return None;
    }
    let (offsets, class) = match path {
        TEXT_LAYOUT_STYLE_PATH => (text_layout_style_offsets(bytes)?, 0x5555),
        PAGE_LAYOUT_STYLE_PATH => (
            rjtd_core::document_text::page_layout_style_offsets(bytes)?,
            PAGE_LAYOUT_STYLE_RECORD_CODE,
        ),
        _ => return None,
    };
    let summary = summarize_style_stream(bytes);
    if summary.record_layout() != StyleStreamRecordLayout::SsmgSlots
        || offsets.len() != summary.records().len()
    {
        return None;
    }
    offsets
        .into_iter()
        .zip(summary.records())
        .map(|((number, offset), record)| {
            (offset == record.offset() && record.code() == class).then(|| (number, record.clone()))
        })
        .collect()
}

pub(super) fn style_fonts(doc: &Document) -> Option<BTreeMap<u16, u16>> {
    fonts_from_styles(&indexed_styles(doc)?)
}

pub(super) fn fonts_from_styles(
    summary: &BTreeMap<u16, rjtd_core::style_stream::StyleStreamRecordSummary>,
) -> Option<BTreeMap<u16, u16>> {
    let mut fonts = BTreeMap::new();
    for (&number, record) in summary {
        for sub in record.subrecords().iter().filter(|s| s.code() == 0x5004) {
            if let [0, 0, 0x41 | 0x47 | 0x5f, 0, 0, hi, lo, ..] = sub.payload() {
                let font = u16::from_be_bytes([*hi, *lo]);
                if font == 0 || fonts.insert(number, font).is_some() {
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

// On the absolute-pitch profile a type-8 pair lasts through the wrapped
// lines of a paragraph. Other rows use the largest character plus the
// ordinary gap. Never spread an unexplained remainder across the page.
pub(super) fn absolute_lines(
    doc: &Document,
    sheet: &Sheet,
    rows: &[Row],
    first_font: u16,
    saved: u32,
) -> Option<Vec<StyledLine>> {
    let resolver = crate::document_text_text_style::document_text_style_resolver(doc)?;
    let flow = doc.document_text_flow()?;
    let gap = sheet.pitch.checked_sub(u32::from(sheet.font))?;
    let mut total = 0u32;
    let mut pitch = None;
    let mut out = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        if row.flag_word & 2 != 0 {
            pitch = None;
        }
        let mut font = sheet.font;
        let mut ruled = false;
        for event in flow.events_overlapping(row.unit_start..row.unit_end) {
            if event.record_class() == Some(0x10) && !event.empty_row_header() {
                let raw = event.verified_row_words()?;
                match raw.get(4..raw.len().checked_sub(6)?)? {
                    [0x20, 4, 8, a, 8, b, 0x26, 5, _, _, _, _, _]
                        if a == b && row.flag_word & 2 != 0 && pitch.is_none() && *a > 0 =>
                    {
                        pitch = Some(u32::from(*a))
                    }
                    [0x24, 1, 0..=2]
                    | [0x26, 5, _, _, _, _, _]
                    | [0x24, 1, 0..=2, 0x26, 5, 0, _, _, _, _] => {}
                    _ if event.table_row_header_fields(0).is_some() => ruled = true,
                    _ => return None,
                }
            }
            if event.kind() != DocumentTextFlowKind::Text {
                continue;
            }
            for unit in row.unit_start.max(event.unit_start())..row.unit_end.min(event.unit_end()) {
                font = font.max(indexed::Size::read(&resolver, sheet.font, unit, unit + 1)?.height);
            }
        }
        if (i == 0 && font != first_font)
            // A taller ruled cell is safe here only on an explicit grid.
            // Its maximum em must still reproduce the page endpoint.
            || (ruled && (pitch.is_some() || (font != sheet.font && sheet.view_grid.is_none())))
            || total.checked_add(u32::from(font))? > sheet.body_height
        {
            return None;
        }
        let advance = pitch.unwrap_or(u32::from(font) + gap);
        if i + 1 < rows.len() {
            total = total.checked_add(advance)?;
        }
        out.push(StyledLine {
            advance,
            font,
            anchor_after_text: false,
        });
    }
    (total == saved).then_some(out)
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

/// Header and note styles shared by the landscape sheets. The view stores a
/// proportional gap in thousandths. The default font and PageMark pitch
/// independently check that interpretation before it reaches other styles.
pub(super) struct PanelStyles {
    ratio: u32,
    fonts: [u16; 3],
}

impl PanelStyles {
    pub(super) fn read(doc: &Document, sheet: &Sheet) -> Option<Self> {
        if sheet.columns < 2 {
            return None;
        }
        let [0xc2, hi, lo, 1, _, _, 0, 4, 0, 0, 0, 8] = document_view_style_payload(doc, 0x100b)?
        else {
            return None;
        };
        let ratio = u32::from(u16::from_be_bytes([*hi, *lo]));
        let default = u32::from(sheet.font);
        if default + default * ratio / 1000 != sheet.pitch {
            return None;
        }
        let summary = indexed_styles(doc)?;
        let mut fonts = [0; 3];
        for (i, slot) in fonts.iter_mut().enumerate() {
            let record = summary.get(&(6 + i as u16))?;
            let unique = |code| {
                let mut records = record.subrecords().iter().filter(|r| r.code() == code);
                let payload = records.next()?.payload();
                records.next().is_none().then_some(payload)
            };
            match (i, unique(0x5007)?, unique(0x5009)?) {
                (0, [2, 2, 1, 2], [0x68, 0, 0, 0, 200, 1, 0, 0])
                | (1, [2, 2, 1, 3], [0x7c, 0, 0, 0, 0, 0, 200, 1, 0, 0])
                | (2, [2, 2, 0], [0x40, 1, 0x1f, ..]) => {}
                _ => return None,
            }
            let [0, 0, 0x5f | 0x41, 0, 0, a, b, ..] = unique(0x5004)? else {
                return None;
            };
            let em = u16::from_be_bytes([*a, *b]);
            if u32::from(em) < default / 2 || u32::from(em) > default * 2 {
                return None;
            }
            *slot = em;
        }
        Some(Self { ratio, fonts })
    }

    pub(super) fn line(&self, sheet: &Sheet, id: u16, last: bool) -> Option<(u16, u32)> {
        let font = *self.fonts.get(usize::from(id.checked_sub(6)?))?;
        let em = u32::from(font);
        // Only the end of a heading carries the extra spacing. In the
        // bordered variant the inset is also present in the second PageMark.
        let after = match (id, last) {
            (6, true) => u32::from(sheet.font) / 8,
            (7, true) => em * 200 / 1000,
            _ => 0,
        };
        Some((font, em + em * self.ratio / 1000 + after))
    }
}
