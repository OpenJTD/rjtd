//! Keep a numbered label on the near side of a saved formula. This refines
//! an admitted sheet, never the page count or the editable text.
use super::*;

fn label_fits(text: &str, number: usize, font: u16, width: u32) -> bool {
    let mut chars = text.trim_start_matches(' ').chars();
    chars.next() == Some('（')
        && chars
            .next()
            .is_some_and(|ch| matches!(ch, '１'..='９') && (ch as usize - '０' as usize) == number)
        && chars.next() == Some('）')
        && chars.next().is_none()
        && text_display_column_width(text) as u64 * u64::from(font) <= u64::from(width) * 2
}

// A tall formula can start on the empty row above the label. Its anchor
// determines the frame top, while the numbered text keeps its own row.
pub(super) fn labels(
    doc: &Document,
    sheet: &Sheet,
    anchors: &[FrameAnchor],
    marks: &[PageMarkRecordHeader],
    pages: &[Vec<Slice>],
) -> Option<Vec<(usize, RecordedSlot)>> {
    if pages.len() != 2
        || !doc
            .object_embedding_frames()
            .iter()
            .any(|f| f.class_name() == "JSEQ.Document.3")
        || !document_has_success_data_test_projection_evidence(doc)
        || read_be16_at(raw_stream_bytes(doc, "/LineMark")?, 0)? != 0x0908
    {
        return None;
    }
    checked_frame_directory(doc)?;
    let [2, hi, lo] = document_view_style_payload(doc, 0x100d)? else {
        return None;
    };
    let capacity = u32::from(u16::from_be_bytes([*hi, *lo]));
    let last = marks.first()?.line_end;
    let saved = metrics::endpoint(doc, sheet, marks, 0)?;
    if last.checked_add(1)? != capacity
        || capacity.checked_mul(sheet.pitch)? != sheet.body_height
        || saved.first_font != sheet.font
        || saved.last_top != last.checked_mul(sheet.pitch)?
    {
        return None;
    }

    let mut formulas = embedding_frame_diagnostics(doc)
        .into_iter()
        .filter(|d| d.frame.class_name() == "JSEQ.Document.3" || d.jseq3_formula.is_some())
        .collect::<Vec<_>>();
    if formulas.len() != 4 {
        return None;
    }
    formulas.sort_by_key(|d| d.frame.frame_ref());
    let mut labels = Vec::with_capacity(formulas.len());
    let mut bottom = sheet.top;
    for (i, d) in formulas.into_iter().enumerate() {
        let id = u16::try_from(d.frame.frame_ref()).ok()?;
        let mut owners = anchors.iter().filter(|a| a.id == id);
        let a = owners.next()?;
        let frame = frame_at(doc, id)?;
        let raw = frame.raw_bytes();
        let snapshot = d.embedded_press_snapshot?;
        let [x, y, w, h] = sheet.frame_bounds(frame, a)?;
        if a.page != 1
            || a.x != sheet.left
            || owners.next().is_some()
            || read_be16_at(raw, 8)? != 1
            || raw.get(16..20)? != [0, 1, 0, 1]
            || read_be16_at(raw, 22)? != 0
            || read_be16_at(raw, 46)? != 1
            || read_be16_at(raw, 54)? != 0x100
            || d.frame.class_name() != "JSEQ.Document.3"
            || doc.object_embedding_frames().iter().any(|f| {
                f.row_index() != d.frame.row_index()
                    && (f.frame_ref() == d.frame.frame_ref()
                        || f.embedding_index() == d.frame.embedding_index())
            })
            || (d.frame.primary_width(), d.frame.primary_height())
                != (frame.width(), frame.height())
            || (d.frame.frame_width(), d.frame.frame_height()) != (w, h)
            || (snapshot.width(), snapshot.height()) != (w, h)
            || !snapshot.formula.as_ref()?.matches(d.jseq3_formula?)
            || y < bottom
            || y + h > sheet.top + sheet.body_height
            || x + w > sheet.left + sheet.body_width
        {
            return None;
        }
        let offset = a.y.checked_sub(sheet.top)?;
        if !offset.is_multiple_of(sheet.pitch) {
            return None;
        }
        let row = u16::try_from(offset.checked_div(sheet.pitch)?).ok()?;
        bottom = y + h;
        let mut adjacent = pages[0]
            .iter()
            .enumerate()
            .filter(|(_, s)| s.slot.top < bottom && s.slot.top + u32::from(s.slot.font) > y);
        let (index, line) = adjacent.next()?;
        let mut slot = line.slot;
        let gap = x
            .checked_sub(u32::from(frame.corner_radius()))?
            .checked_sub(slot.x)?;
        let text = paragraph_text(paragraph_by_index(doc, line.paragraph)?);
        if adjacent.next().is_some()
            || slot.kind != SlotKind::Flow
            || slot.x != a.x
            || slot.font != sheet.font
            || slot.top < y
            || slot.top + u32::from(slot.font) > bottom
            || line.start != 0
            || line.end != text.chars().count()
            || !label_fits(&text, i + 1, slot.font, gap)
        {
            return None;
        }
        slot.width = gap;
        slot.kind = SlotKind::FormulaLabel {
            id,
            top: u16::try_from(y).ok()?,
            row,
        };
        labels.push((index, slot));
    }
    Some(labels)
}

impl RecordedSlot {
    pub(crate) fn has_formula_labels(lines: &[PageTextLine]) -> bool {
        lines.iter().any(|l| {
            matches!(
                l.recorded_slot.map(|s| s.kind),
                Some(SlotKind::FormulaLabel { .. })
            )
        })
    }

    pub(crate) fn formula_frame(
        lines: &[PageTextLine],
        d: EmbeddingFrameDiagnostic<'_>,
    ) -> Option<([f32; 4], u16)> {
        let f = d.frame_record?;
        d.jseq3_formula?;
        lines.iter().find_map(|line| {
            let s = line.recorded_slot?;
            let SlotKind::FormulaLabel { id, top, row } = s.kind else {
                return None;
            };
            (id == f.object_id() && u32::from(id) == d.frame.frame_ref()).then(|| {
                let rect = [
                    s.x + u32::from(f.x()),
                    u32::from(top),
                    u32::from(f.width()),
                    u32::from(f.height()),
                ];
                (rect.map(hundredth_millimeters_to_css_px), row)
            })
        })
    }
}

#[test]
fn numbered_label_needs_room_for_the_entire_prefix() {
    assert!(label_fits("  （２）", 2, 400, 1600));
    assert!(!label_fits("  （２）", 2, 400, 1599));
    assert!(!label_fits("  （１）", 2, 400, 2000));
    assert!(!label_fits("  （２）A", 2, 400, 2000));
}
