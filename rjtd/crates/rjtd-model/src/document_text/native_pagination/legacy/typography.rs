//! A source row already has a break. Derive the pitch independently of
//! its font size, and only for an unscaled run in a single saved face.
use super::*;
use rjtd_core::document_text::{DocumentTextStyleResolver, DocumentTextStyleTypedValue::*};

impl RecordedSlot {
    pub(crate) fn spaced(x: u32, top: u32, width: u32, font: u16, s: JapaneseSpacing) -> Self {
        Self {
            x,
            top,
            width,
            font,
            kind: SlotKind::Spaced(s),
            advance: None,
        }
    }

    pub(crate) fn spacing(self) -> Option<JapaneseSpacing> {
        match self.kind {
            SlotKind::Spaced(s) | SlotKind::Heading(s) | SlotKind::Named { spacing: s, .. } => {
                Some(s)
            }
            _ => None,
        }
    }
}

pub(super) struct Body<'a> {
    doc: &'a Document,
    resolver: DocumentTextStyleResolver,
    id: u16,
    font: u16,
    tracking: u16,
}

impl<'a> Body<'a> {
    pub(super) fn read(doc: &'a Document, layout: PageLayout) -> Option<Self> {
        let font = doc.default_font_size_mm100_candidate()?;
        let id = crate::document_text_text_style::default_font_id(doc)?;
        doc.source_font(id)?.japanese_face()?;
        let style = document_view_style_payload(doc, 0x1006)?;
        let track = match style.get(13..)? {
            [3, 0, 2, a, b, 0, 0] | [3, 0, 3, 1, a, b, 0, 0] => u16::from_be_bytes([*a, *b]),
            _ => return None,
        };
        let width = css_px_to_hundredth_millimeters(layout.body_width_px());
        let tracking = match document_view_style_payload(doc, 0x100b)? {
            // Prefer an explicit number of half-width columns. Ruby profiles
            // may reserve more space per cell than the stored tracking alone.
            [0x82, _, _, hi, lo, 0, 4, 0, 0, 0, 8] | [0x83, 1, _, _, hi, lo, 0, 4, 0, 0, 0, 8] => {
                let cells = u64::from(u16::from_be_bytes([*hi, *lo]));
                let base = cells * u64::from(font);
                let pitch = (u64::from(width) * 2048 + base / 2).checked_div(base)?;
                u16::try_from(pitch.checked_sub(1024)?).ok()?
            }
            [2, _, _, 0, 4, 0, 0, 0, 8] | [0xc2, _, _, 1, _, _, 0, 4, 0, 0, 0, 8] => track,
            _ => return None,
        };
        if tracking > 128 {
            return None;
        }
        Some(Self {
            doc,
            resolver: document_text_style_resolver(doc)?,
            id,
            font,
            tracking,
        })
    }

    pub(super) fn place(&self, slot: &mut RecordedSlot, line: &PageTextLine, continued: bool) {
        if slot.kind != SlotKind::Flow || slot.advance.is_some() {
            return;
        }
        let Some(face) = self.line_face(line, slot.font) else {
            return;
        };
        let Some(spacing) = JapaneseSpacing::new(face, self.tracking)
            .and_then(|s| s.fitted(line.text(), slot.width, u32::from(slot.font), continued))
        else {
            return;
        };
        slot.kind = SlotKind::Spaced(spacing);
    }

    fn line_face(&self, line: &PageTextLine, expected: u16) -> Option<JapaneseFace> {
        let mut family = None;
        let mut ruby = false;
        for f in page_text_line_fragments(self.doc, line) {
            let span = f.source_span?;
            // The physical row already owns the base and reading.
            // A fixed-width base can keep its pitch without splitting ruby.
            ruby |= f.ruby_annotation.is_some();
            let value = |k| {
                self.resolver
                    .uniform_optional_value_in_range(span.unit_start(), span.unit_end(), k)
            };
            let id = match value(3)? {
                None | Some(U16(0xffff)) => self.id,
                Some(U16(n @ 0..=0xfffc)) => n,
                _ => return None,
            };
            let size = match value(2)? {
                None | Some(U16(0)) => self.font,
                Some(U16(n @ 1..=0xfffc)) => n,
                _ => return None,
            };
            if size != expected
                || family.replace(id).is_some_and(|other| other != id)
                || ![4, 5]
                    .iter()
                    .all(|&k| matches!(value(k), Some(None | Some(U8(0 | 100)))))
            {
                return None;
            }
        }
        let face = self.doc.source_font(family?)?.japanese_face()?;
        (!ruby || face != JapaneseFace::ProportionalGothic).then_some(face)
    }
}

// In the partial LineMark profile a previous save can leave a short
// continuation of the first paragraph on a row of its own. Only reflow
// that soft break when the page endpoint confirms the enlarged first em
// and every source character can be placed at its own size. Do not move
// a paragraph across a page boundary or reinterpret a literal newline.
pub(super) fn heading(
    doc: &Document,
    sheet: &Sheet,
    marks: &[PageMarkRecordHeader],
    rows: &[ShanaiLanLineMarkInterval],
    page: &[Slice],
) -> Option<Vec<Slice>> {
    let [first, tail, next, ..] = page else {
        return None;
    };
    let [a, b, ..] = rows else { return None };
    let saved = metrics::endpoint(doc, sheet, marks, 0)?;
    let extra = u32::from(saved.first_font.checked_sub(sheet.font)?);
    if extra == 0
        || extra > sheet.pitch
        || marks.first()?.line_end.checked_add(1)? as usize != rows.len()
        || (rows.len() as u32 - 1)
            .checked_mul(sheet.pitch)?
            .checked_add(extra)?
            != saved.last_top
        || a.flag_word != 3
        || b.flag_word != 0
        || a.unit_end != b.unit_start
        || first.start != 0
        || first.end != tail.start
        || first.paragraph != tail.paragraph
        || next.paragraph == tail.paragraph
        || first.slot.top != sheet.top
        || tail.slot.top != sheet.top + sheet.pitch + extra
        || first.slot.x != sheet.left
        || first.slot.width != sheet.body_width
        || page
            .iter()
            .any(|s| s.slot.kind != SlotKind::Flow || s.slot.advance.is_some())
        || page[2..]
            .iter()
            .any(|s| s.slot.top < tail.slot.top + sheet.pitch)
    {
        return None;
    }
    let header = doc.document_text_flow()?.record_at(a.unit_start)?;
    if header.verified_row_words()? != [28, 16, 13, 0, 0x24, 1, 0, 65535, 0, 13, 0, 16, 31] {
        return None;
    }
    let start = header.unit_end();
    let end = b.unit_end.checked_sub(1)?;
    let raw = raw_stream_bytes(doc, "/DocumentText")?;
    if read_be16_at(raw, end.checked_mul(2)?)? != 10
        || a.unit_end.checked_sub(start)? != first.end
        || end.checked_sub(start)? != tail.end
    {
        return None;
    }
    let resolver = document_text_style_resolver(doc)?;
    let U16(id) = resolver.uniform_value_in_range(start, end, 3)? else {
        return None;
    };
    let face = doc.source_font(id)?.japanese_face()?;
    if face != JapaneseFace::ProportionalGothic {
        return None;
    }
    let [3, 0, 2, hi, lo, 0, 0] = document_view_style_payload(doc, 0x1006)?.get(13..)? else {
        return None;
    };
    let spacing = JapaneseSpacing::new(face, u16::from_be_bytes([*hi, *lo]))?;
    let paragraph = paragraph_by_index(doc, first.paragraph)?;
    let parts = paragraph_line_fragments(paragraph, first.paragraph, 0, tail.end);
    let mut pieces = Vec::new();
    let mut used = 0u32;
    let mut cursor = 0;
    for fragment in resolved_style_fragments(doc, parts, &resolver) {
        let span = fragment.source_span?;
        if fragment.char_start != cursor
            || span.unit_start() != start + cursor
            || span.unit_end() != start + fragment.char_end
            || fragment.ruby_annotation.is_some()
            || !JapaneseSpacing::supports(&fragment.text)
        {
            return None;
        }
        let from = span.unit_start();
        let to = span.unit_end();
        if ![4, 5].iter().all(|&key| {
            matches!(
                resolver.uniform_optional_value_in_range(from, to, key),
                Some(None | Some(U8(0 | 100)))
            )
        }) {
            return None;
        }
        let font = indexed::Size::read(&resolver, sheet.font, from, to)?.height;
        if (cursor == 0 && font != saved.first_font) || font > saved.first_font {
            return None;
        }
        let width = spacing.width_mm100(&fragment.text, font)?;
        let slot = RecordedSlot {
            x: sheet.left + used,
            top: sheet.top + (u32::from(saved.first_font - font) * 7 + 4) / 8,
            width,
            font,
            kind: SlotKind::Heading(spacing),
            advance: None,
        };
        used = used.checked_add(width)?;
        if width == 0 || used > sheet.body_width {
            return None;
        }
        pieces.push(Slice {
            paragraph: first.paragraph,
            start: cursor,
            end: fragment.char_end,
            slot,
        });
        cursor = fragment.char_end;
    }
    (cursor == tail.end && pieces.len() > 1).then_some(pieces)
}

// Paragraph item 0026 in mode 0 gives half-cell counts. Admit only
// matching trailing values and checked, single-column view grids.
#[derive(Clone, Copy)]
pub(super) struct Insets {
    left: u16,
    right: u16,
    first: u16,
    align: u16,
}

pub(super) fn grid_width(sheet: &Sheet, font: u16, columns: usize) -> Option<u32> {
    let cells = u64::from(sheet.view_grid?);
    let scaled = u64::from(sheet.body_width) * 2 * u64::from(font);
    let divisor = cells * u64::from(sheet.font);
    let w = scaled
        .checked_mul(columns.try_into().ok()?)?
        .checked_div(divisor)?;
    w.try_into().ok()
}

impl Insets {
    pub(super) fn read(header: &DocumentTextFlowEvent) -> Option<Self> {
        let words = header.verified_row_words()?;
        let mut items = words.get(4..words.len().checked_sub(6)?)?;
        let mut align = 0;
        if let [0x24, 1, a @ 0..=2, rest @ ..] = items {
            align = *a;
            items = rest;
        } else if let [0x20, 4, 8, a, 8, b, rest @ ..] = items
            && a == b
            && *a > 0
        {
            items = rest;
        }
        let [0x26, 5, 0, left, right, first, last] = *items else {
            return None;
        };
        (right == last).then_some(Self {
            left,
            right,
            first,
            align,
        })
    }

    pub(super) fn apply(
        self,
        doc: &Document,
        sheet: &Sheet,
        line: &mut Slice,
        first: bool,
    ) -> Option<()> {
        let slot = &mut line.slot;
        if slot.kind != SlotKind::Flow || slot.x != sheet.left || slot.width != sheet.body_width {
            return None;
        }
        let left = grid_width(
            sheet,
            sheet.font,
            usize::from(if first { self.first } else { self.left }),
        )?;
        let right = grid_width(sheet, sheet.font, usize::from(self.right))?;
        let width = slot.width.checked_sub(left)?.checked_sub(right)?;
        if width < u32::from(slot.font) {
            return None;
        }
        let shift = if self.align == 0 {
            0
        } else {
            let paragraph = paragraph_by_index(doc, line.paragraph)?;
            let columns = paragraph_line_fragments(paragraph, line.paragraph, line.start, line.end)
                .iter()
                .map(|f| text_display_column_width(&f.text))
                .sum();
            let used = grid_width(sheet, slot.font, columns)?;
            width.saturating_sub(used) * u32::from(self.align) / 2
        };
        slot.x += left + shift;
        slot.width = width - shift;
        Some(())
    }
}
