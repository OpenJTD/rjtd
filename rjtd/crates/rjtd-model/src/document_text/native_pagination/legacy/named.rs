//! Named body styles in the saved banner profile. The style em sets
//! paragraph indents. Individual runs can have a different printing em.
//! Preserve each verified physical break and never move an anchored frame.
use super::*;
use rjtd_core::document_text::{DocumentTextStyleResolver, DocumentTextStyleTypedValue::*};

pub(super) struct Styles {
    resolver: DocumentTextStyleResolver,
    fonts: BTreeMap<u16, u16>,
    indents: BTreeMap<u16, Paragraph>,
}

#[derive(Clone, Copy)]
pub(super) struct Paragraph {
    font: u16,
    face: Option<u16>,
    first: u16,
    left: u16,
    label: u16,
}

impl RecordedSlot {
    pub(crate) fn inherited_face(self) -> Option<u16> {
        if let SlotKind::Named { inherited_face, .. } = self.kind {
            inherited_face
        } else {
            None
        }
    }
}

// The 0047 form adds a face pair after the em. The first ID is a
// horizontal Japanese font in the observed FFFE inheritance profile.
// Retain the normal document fallback for any other form.
fn style_face(doc: &Document, payload: &[u8]) -> Option<u16> {
    if payload.get(..5)? != [0, 0, 0x47, 0, 0] || payload.get(9..13)? != [0xff, 0xfe, 0x80, 0] {
        return None;
    }
    let suffix = match payload.get(13..)? {
        [0x30, rest @ ..] | [0x33, 0, 0, 0, rest @ ..] => rest,
        _ => return None,
    };
    if suffix != [0x80, 0, 0x80, 0, 2, 0x80, 0, 0] {
        return None;
    }
    let id = read_be16_at(payload, 7)?;
    doc.source_font(id)?.japanese_face()?;
    Some(id)
}

impl Styles {
    pub(super) fn read(doc: &Document) -> Option<Self> {
        let styles = spacing::indexed_styles(doc)?;
        let fonts = spacing::fonts_from_styles(&styles)?;
        let mut indents = BTreeMap::new();
        for (id, record) in styles {
            let mut items = record.subrecords().iter().filter(|s| s.code() == 0x5009);
            let Some(item) = items.next() else { continue };
            let (first, left) = match item.payload() {
                [0x40, 1, 0, 0] => (0, 0),
                [0x40, 1, 0x1f, 0, values @ ..]
                    if values.len() == 17
                        && values[16] == 0
                        && read_be32_at(values, 4)? == 0
                        && read_be32_at(values, 12)? == 0 =>
                {
                    (
                        u16::try_from(read_be32_at(values, 0)?).ok()?,
                        u16::try_from(read_be32_at(values, 8)?).ok()?,
                    )
                }
                _ => continue,
            };
            if items.next().is_some() || left < first {
                return None;
            }
            let font = *fonts.get(&id)?;
            let face = record
                .subrecords()
                .iter()
                .find(|s| s.code() == 0x5004)
                .and_then(|s| style_face(doc, s.payload()));
            indents.insert(
                id,
                Paragraph {
                    font,
                    face,
                    first,
                    left,
                    label: left.saturating_sub(first).saturating_sub(2),
                },
            );
        }
        if !indents.values().any(|p| p.label > 0) {
            return None;
        }
        Some(Self {
            resolver: document_text_style_resolver(doc)?,
            fonts,
            indents,
        })
    }

    pub(super) fn paragraph(&self, header: &DocumentTextFlowEvent) -> Option<Paragraph> {
        let words = header.verified_row_words()?;
        let [0, 1, id, rest @ ..] = words.get(4..words.len().checked_sub(6)?)? else {
            return None;
        };
        let mut rest = rest;
        let mut style = *self.indents.get(id)?;
        match rest {
            [0x20, 4, 9, 1100, 255, 0, tail @ ..] => rest = tail,
            [0x20, 4, 9, a @ (800 | 900 | 1100), 9, b, tail @ ..] if a == b => rest = tail,
            _ => {}
        }
        if let [0x26, 5, 0, left, 0, first, 0] = rest {
            style.first = *first;
            style.left = *left;
        } else if !rest.is_empty() {
            return None;
        }
        Some(style)
    }

    pub(super) fn line(
        &self,
        doc: &Document,
        sheet: &Sheet,
        row: ShanaiLanLineMarkInterval,
        line: &Slice,
        style: Paragraph,
    ) -> Option<Vec<Slice>> {
        if line.slot.kind != SlotKind::Flow
            || line.slot.advance.is_some()
            || line.slot.x != sheet.left
            || line.slot.width != sheet.body_width
            || line.slot.top.checked_add(u32::from(style.font))? > sheet.top + sheet.body_height
        {
            return None;
        }
        let paragraph = paragraph_by_index(doc, line.paragraph)?;
        let fragments = paragraph_line_fragments(paragraph, line.paragraph, line.start, line.end);
        let em = u32::from(style.font);
        let first = row.flag_word & 2 != 0;
        let mut used = u32::from(if first { style.first } else { style.left }) * em / 2;
        let baseline = line.slot.top.checked_add((em * 7 + 4) / 8)?;
        let mut pieces = Vec::new();
        let mut cursor = line.start;
        for f in resolved_style_fragments(doc, fragments, &self.resolver) {
            let span = f.source_span?;
            let (start, end) = (span.unit_start(), span.unit_end());
            if f.char_start != cursor
                || f.char_end <= cursor
                || start < row.unit_start
                || end > row.unit_end
                || end.checked_sub(start)? != f.text.encode_utf16().count()
                || f.ruby_annotation.is_some()
                || !JapaneseSpacing::supports(&f.text)
            {
                return None;
            }
            let val = |key| {
                self.resolver
                    .uniform_optional_value_in_range(start, end, key)
            };
            if !matches!(val(4)?, None | Some(U8(0 | 100)))
                || !matches!(val(5)?, None | Some(U8(0 | 100)))
            {
                return None;
            }
            let font = match val(2)? {
                Some(U16(v @ 1..=0xfffc)) => v,
                None | Some(U16(0)) => match val(1)? {
                    None | Some(U16(0 | 0xffff)) => style.font,
                    Some(U16(id)) => *self.fonts.get(&id)?,
                    _ => return None,
                },
                _ => return None,
            };
            if font > style.font {
                return None;
            }
            let track = match val(18)? {
                None | Some(U16(0)) => 0,
                Some(U16(t)) if matches!(val(20)?, Some(U32(flags)) if flags&0x100!=0) => t,
                _ => return None,
            };
            // A direct font or another character style wins over the
            // paragraph. Never infer inheritance from an ambiguous range.
            let inherited_face = if matches!(val(3), Some(None | Some(U16(0xffff))))
                && matches!(val(1), Some(None | Some(U16(0 | 0xffff))))
            {
                style.face
            } else {
                None
            };
            let spacing = JapaneseSpacing::marked(track)?;
            let width = spacing.width_mm100(&f.text, font)?;
            let mut slot = RecordedSlot {
                x: sheet.left.checked_add(used)?,
                top: baseline.checked_sub((u32::from(font) * 7 + 4) / 8)?,
                font,
                width,
                advance: None,
                kind: SlotKind::Named {
                    spacing,
                    inherited_face,
                },
            };
            // The 0007/020d inline group is a possible distributed label.
            // Accept it only when its extent independently agrees with the
            // named hanging indent, leaving one em before the value.
            let label = if first && cursor == line.start && style.label > 0 {
                label_width(doc, start, end, style)?
            } else {
                None
            };
            if let Some(extent) = label {
                let n = u32::try_from(f.char_end - f.char_start).ok()?;
                let size = u32::from(font);
                if track != 0
                    || n < 2
                    || n.checked_mul(size)? > extent
                    || !f.text.chars().all(|c| JapaneseSpacing::half_cells(c) == 2)
                {
                    return None;
                }
                slot.width = size;
                for i in 0..n {
                    let dx = u64::from(extent - size) * u64::from(i) / u64::from(n - 1);
                    let start = cursor + i as usize;
                    let x = slot.x.checked_add(dx.try_into().ok()?)?;
                    pieces.push(Slice {
                        paragraph: line.paragraph,
                        start,
                        end: start + 1,
                        slot: RecordedSlot { x, ..slot },
                    });
                }
                used = used.checked_add(extent)?;
            } else {
                pieces.push(Slice {
                    paragraph: line.paragraph,
                    start: cursor,
                    end: f.char_end,
                    slot,
                });
                used = used.checked_add(width)?;
            }
            if used > sheet.body_width {
                return None;
            }
            cursor = f.char_end;
        }
        (cursor == line.end && !pieces.is_empty()).then_some(pieces)
    }
}

fn label_width(doc: &Document, start: usize, end: usize, style: Paragraph) -> Option<Option<u32>> {
    let flow = doc.document_text_flow()?;
    let Some(marker) = start.checked_sub(19).and_then(|u| flow.record_at(u)) else {
        return Some(None);
    };
    let [28, 0, 12, 0, 7, width, 0x020d, 0, 12, 0, 0, 31] = marker.raw_words() else {
        return Some(None);
    };
    let inline = flow.event_ending_at(end.checked_add(1)?)?;
    let head = flow.event_ending_at(start.checked_sub(1)?)?;
    let tail = flow.event_ending_at(end.checked_add(5)?)?;
    if *width != style.label.checked_mul(10)?
        || head.raw_words() != [1, 7, 0, 0, 3]
        || inline.kind() != DocumentTextFlowKind::Inline
        || inline.unit_start() != start - 1
        || tail.raw_words() != [5, 0, 1, 31]
    {
        return None;
    }
    Some(Some(u32::from(style.label) * u32::from(style.font) / 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_the_complete_named_face_pair_and_one_matching_font() {
        let mut raw = vec![0; 30];
        raw[1] = 7;
        raw[25] = 0x80;
        raw[29] = 1;
        let font = DocumentFont::new("/Font", 7, 0, "特太ゴシック体", raw);
        let mut doc = Document::from_plain_text("");
        let mut style = [
            0, 0, 0x47, 0, 0, 1, 128, 0, 7, 0xff, 0xfe, 0x80, 0, 0x30, 0x80, 0, 0x80, 0, 2, 0x80,
            0, 0,
        ];
        assert_eq!(style_face(&doc, &style), None);
        doc.push_font(font.clone());
        assert_eq!(style_face(&doc, &style), Some(7));
        for n in 0..style.len() {
            assert_eq!(style_face(&doc, &style[..n]), None);
        }
        style[10] = 0xff;
        assert_eq!(style_face(&doc, &style), None);
        style[10] = 0xfe;
        doc.push_font(font);
        assert_eq!(style_face(&doc, &style), None);
    }
}
