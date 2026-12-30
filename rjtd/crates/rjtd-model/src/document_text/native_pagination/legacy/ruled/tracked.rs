//! A single horizontal grid with a saved tracking increment instead of
//! a view column count. Admit this only if the nominal pitch reproduces
//! the whole grid and the positive prefix covers the physical text.
use super::*;
use rjtd_core::document_text::DocumentTextStyleResolver;
use rjtd_core::layout_mark::line_mark::LineMarkDeltas;

pub(super) struct Grid {
    pub(super) resolver: DocumentTextStyleResolver,
    track: u16,
}

impl Grid {
    pub(super) fn read(
        doc: &Document,
        sheet: &Sheet,
        rows: &[ShanaiLanLineMarkInterval],
        grid: u16,
    ) -> Option<Self> {
        if sheet.columns != 1
            || sheet.view_grid.is_some()
            || grid == 0
            || !matches!(
                document_view_style_payload(doc, 0x100b)?,
                [2, _, _, 0, 4, 0, 0, 0, 8]
            )
        {
            return None;
        }
        let [3, 0, 2, a, b, 0, 0] = document_view_style_payload(doc, 0x1006)?.get(13..)? else {
            return None;
        };
        let track = u16::from_be_bytes([*a, *b]);
        let pitch = (u32::from(sheet.font) * (1024 + u32::from(track)) + 512) / 1024;
        if track == 0 || track > 512 || pitch.checked_mul(u32::from(grid))? != 4 * sheet.body_width
        {
            return None;
        }
        let line = raw_stream_bytes(doc, "/LineMark")?;
        let array = LineMarkDeltas::new(line);
        let n = rows.len();
        let [2, hi, lo] = document_view_style_payload(doc, 0x100d)? else {
            return None;
        };
        let capacity = usize::from(u16::from_be_bytes([*hi, *lo]));
        let page = raw_stream_bytes(doc, "/PageMark")?;
        if !line.starts_with(&[9, 8, 0, 0, 0, 1])
            || array.complete_count()? != n + 1
            || read_be32_at(line, 10)? as usize != n + 1
            || read_be32_at(line, 14)? as usize != n
            || !matches!(array.record(n)?, (i16::MIN..=-1, 2))
            || rows.first()?.flag_word != 3
            || rows.last()?.delta() != 1
            || rows[1..].iter().any(|r| r.flag_word != 2)
            || n >= capacity
            || read_be32_at(page, 12)? != 0
            || read_be32_at(page, 16)? != 0x10000
            || read_be32_at(page, 20)? != 0
            || read_be32_at(page, 24)?.checked_add(2)? as usize != capacity
            || read_be32_at(page, 62)? != 1
            || read_be32_at(page, 66)? != 0x10000
            || read_be32_at(page, 70)?.checked_add(1)? as usize != capacity
        {
            return None;
        }
        Some(Self {
            resolver: document_text_style_resolver(doc)?,
            track,
        })
    }

    pub(super) fn height(&self, events: &[DocumentTextFlowEvent], font: u16) -> Option<u16> {
        let mut h = font;
        for e in events
            .iter()
            .filter(|e| e.kind() == DocumentTextFlowKind::Text)
        {
            for unit in e.unit_start()..e.unit_end() {
                h = h.max(indexed::Size::read(&self.resolver, font, unit, unit + 1)?.height);
            }
        }
        Some(h)
    }

    pub(super) fn place(
        &self,
        doc: &Document,
        cell: &Slice,
        height: u16,
        align: u16,
    ) -> Option<Vec<Slice>> {
        let mut parts = indexed::tracked(doc, &self.resolver, cell, height, self.track)?;
        let last = parts.last()?.slot;
        let spare = (cell.slot.x + cell.slot.width).checked_sub(last.x + last.width)?;
        let shift = match align {
            1 => spare / 2,
            2 => spare,
            255 => 0,
            _ => return None,
        };
        for p in &mut parts {
            p.slot.x += shift;
            p.slot.kind = SlotKind::TrackedCell;
        }
        Some(parts)
    }
}
