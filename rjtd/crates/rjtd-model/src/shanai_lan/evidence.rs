//! The one-sheet diagram projection replaces normal pagination. A title
//! string or a large number of drawing commands cannot establish that all
//! of the text and frames belong on the first sheet.
use crate::*;
use rjtd_core::fdm_index::{
    FDM_INDEX_ENTRY_BYTES, FDM_INDEX_HEADER_BYTES, fdm_index_declared_count,
};
use rjtd_core::layout_mark::line_mark::{
    BASE_UNIT, HEADER_BYTES, LineMarkDeltas, RECORD_BYTES, terminal_reset,
};

pub(crate) fn document_has_shanai_lan_fdm_command_evidence(doc: &Document) -> bool {
    let n = doc.object_frame_records().len();
    (30..=u16::MAX as usize).contains(&n)
        && doc.metadata().saved_logical_page_count_candidate() == Some(1)
        && doc.page_size_mm100_candidate() == Some((29700, 21000))
        && sheet_anchors(doc, n).is_some()
        && indexed_drawing(doc, n).is_some()
}

fn sheet_anchors(doc: &Document, n: usize) -> Option<()> {
    let line = raw_stream_bytes(doc, "/LineMark")?;
    let pages = raw_stream_bytes(doc, "/PageMark")?;
    let paper = raw_stream_bytes(doc, "/PaperMark")?;
    let flow = doc.document_text_flow()?;
    let end = flow.source_span().unit_end();
    let units = end.checked_sub(BASE_UNIT)?;
    let marks = LineMarkDeltas::new(line);
    let count = marks.complete_count()?.checked_sub(1)?;
    // The first 84-byte page record owns every positive delta. The short
    // capacity records that follow must begin outside that range.
    if !line.starts_with(&[9, 8, 0, 0, 0, 1, 0, 0])
        || line.len() != HEADER_BYTES + RECORD_BYTES * (count + 1)
        || read_be32_at(line, 10)? as usize != count
        || read_be32_at(line, 14)? as usize != count
        || flow.source_span().unit_start() != BASE_UNIT
        || units > i16::MAX as usize - 1
        || marks.record(count)? != (terminal_reset(units), 3)
        || pages.len() != 162
        || paper.len() != 36
        || [
            read_be32_at(pages, 0)?,
            read_be32_at(pages, 4)?,
            read_be32_at(pages, 8)?,
        ] != [3, 16, 2]
        || [
            read_be32_at(paper, 0)?,
            read_be32_at(paper, 4)?,
            read_be32_at(paper, 8)?,
        ] != [3, 12, 2]
    {
        return None;
    }
    for (i, at) in [12, 96, 146].into_iter().enumerate() {
        let page = page_mark_record_header_at(pages, at, &[1])?;
        if page.index as usize != i
            || page.flags != 0x10000
            || page.line_start as usize != i * count
            || page.line_end as usize + 1
                != if i == 2 {
                    i * count + 1
                } else {
                    (i + 1) * count
                }
            || read_be32_at(paper, 12 + 8 * i)? as usize != i
            || read_be32_at(paper, 16 + 8 * i)? != if i == 0 { 0x10010 } else { 0x10000 }
        {
            return None;
        }
    }
    let mut seen = vec![false; n];
    let mut stop = BASE_UNIT;
    for row in marks.intervals() {
        let mut anchor = false;
        for e in flow.events_overlapping(row.unit_start..row.unit_end) {
            if e.record_class() != Some(0) {
                continue;
            }
            let id = usize::from(e.frame_anchor_id()?);
            if e.unit_start() < row.unit_start
                || e.unit_end() > row.unit_end
                || std::mem::replace(seen.get_mut(id)?, true)
            {
                return None;
            }
            anchor = true;
        }
        let flags = 2 | u16::from(row.record_index == 0) | if anchor { 0x8000 } else { 0 };
        if row.flag_word != flags {
            return None;
        }
        stop = row.unit_end;
    }
    if stop != end.checked_add(1)? || seen.contains(&false) {
        return None;
    }
    // The projected slots are read from the saved stream. Never hide an
    // unsaved model edit behind that stream's older text.
    let source = flow
        .events()
        .iter()
        .filter(|e| {
            matches!(
                e.kind(),
                DocumentTextFlowKind::Text | DocumentTextFlowKind::Inline
            )
        })
        .flat_map(|e| e.text().chars())
        .filter(|c| *c != '\n');
    source
        .eq(doc.plain_text().chars().filter(|c| *c != '\n'))
        .then_some(())
}

fn vector_entries(doc: &Document) -> Option<&[ObjectFdmIndexEntryCandidate]> {
    let mut sources = doc
        .object_stream_candidates()
        .iter()
        .filter(|s| !s.fdm_index_entry_candidates().is_empty());
    let source = sources.next()?;
    (sources.next().is_none() && source.path() == "/FigureData/main_data/FDMVector")
        .then_some(source.fdm_index_entry_candidates())
}

fn indexed_drawing(doc: &Document, n: usize) -> Option<()> {
    let figure = raw_stream_bytes(doc, "/Figure")?;
    let index = raw_stream_bytes(doc, "/FigureData/main_data/FDMIndex")?;
    let vector = raw_stream_bytes(doc, "/FigureData/main_data/FDMVector")?;
    let entries = vector_entries(doc)?;
    if entries.len() != n
        || figure.len() != 8 + 16 * n
        || figure[..8] != [0, 1, 0, 4, 0, 2, 0, 1]
        || index.len() != FDM_INDEX_HEADER_BYTES + FDM_INDEX_ENTRY_BYTES * n
        || index[..6] != [3, 11, 0, 1, 0, 2]
        || fdm_index_declared_count(index)? != n
    {
        return None;
    }
    // These are different orderings. Check both directories for complete
    // coverage without interpreting either permutation as paint order.
    let mut figures = vec![false; n];
    let mut frames = vec![false; n];
    let (mut offset, mut boxes, mut images) = (0, 0, 0);
    for (i, (entry, f)) in entries
        .iter()
        .zip(checked_frame_directory(doc)?)
        .enumerate()
    {
        let row = &figure[8 + i * 16..24 + i * 16];
        let id = usize::from(read_be16_at(row, 12)?);
        let order = usize::from(f.object_type()).checked_sub(1)?;
        if row[..12] != [6, 1, 0, 12, 0, 0, 0, 0, 0, 0, 0, 1]
            || read_be16_at(row, 14)? != 0x100
            || std::mem::replace(figures.get_mut(id)?, true)
            || std::mem::replace(frames.get_mut(order)?, true)
            || f.row_index() != i
            || usize::from(f.object_id()) != i
            || f.record_kind() != 0x102
            || f.declared_record_bytes() != 56
            || read_be16_at(f.raw_bytes(), 8)? != 4
            || f.raw_bytes().get(16..24)? != [0, 1, 0, 1, 0, 0, 0, 0]
            || entry.row_index() != i
            || !entry.valid_vector_offset()
            || entry.vector_offset() != offset
            || entry.kind() != 0xb00
            || entry.vector_commands().is_empty()
        {
            return None;
        }
        let p = vector.get(offset..entry.next_vector_offset())?;
        let b = entry.bbox();
        if read_be16_at(p, 0)? != 0x100
            || read_be16_at(p, 2)? != entry.kind() | 0x60
            || usize::from(read_be16_at(p, 4)?) != p.len()
            || [
                read_i32_be_at(p, 20)?,
                read_i32_be_at(p, 24)?,
                read_i32_be_at(p, 28)?,
                read_i32_be_at(p, 32)?,
            ] != [b.left(), b.right(), b.top(), b.bottom()]
        {
            return None;
        }
        offset = entry.next_vector_offset();
        images += usize::from(!entry.segment_image_signature_hits().is_empty());
        boxes += entry
            .vector_commands()
            .iter()
            .filter(|c| c.bbox().is_some())
            .count();
    }
    (offset == vector.len() && images == 2 && boxes >= 100).then_some(())
}

pub(crate) fn document_has_shanai_lan_fdm_frame_evidence(doc: &Document) -> bool {
    if ["/LineMark", "/PageMark", "/PaperMark"]
        .iter()
        .any(|path| raw_stream_bytes(doc, path).is_some())
    {
        return document_has_shanai_lan_fdm_command_evidence(doc);
    }
    // Frame-only diagnostics have no authority to collapse pages. In the
    // unmarked profile require both local image extents to match their IDs.
    let Some([a, b]) = checked_frame_directory(doc) else {
        return false;
    };
    if a.object_id() == b.object_id() || doc.page_size_mm100_candidate().is_some() {
        return false;
    }
    let Some(entries) = vector_entries(doc) else {
        return false;
    };
    let mut images = entries
        .iter()
        .filter(|e| !e.segment_image_signature_hits().is_empty());
    [a, b].iter().all(|frame| {
        images.next().is_some_and(|e| {
            let b = e.bbox();
            e.valid_vector_offset()
                && e.kind() == 0xb00
                && e.row_index() == usize::from(frame.object_id())
                && fdm_frame_record_for_entry(doc, e) == Some(*frame)
                && (b.left(), b.top(), b.right(), b.bottom())
                    == (0, 0, i32::from(frame.width()), i32::from(frame.height()))
        })
    }) && images.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diagram(ids: [u16; 2]) -> Document {
        let mut data = vec![0; 32];
        data[..8].copy_from_slice(b"SsmgV.01");
        data[20..28].copy_from_slice(b"TextV.01");
        data[28..32].copy_from_slice(&30u32.to_be_bytes());
        for (id, letter) in ids.into_iter().zip([65, 66]) {
            data.extend(
                [
                    28, 0, 14, 0, 48, 65535, 0x507, 18, id, 0, 14, 0, 0, 31, letter,
                ]
                .into_iter()
                .flat_map(u16::to_be_bytes),
            );
        }
        let mut doc = Document::from_plain_text("AB");
        doc.document_text_flow = Some(DocumentTextFlow::from_map(
            "/DocumentText",
            &data,
            &map_document_text(&data),
        ));
        let line = [
            0x908u16,
            0,
            1,
            0,
            3,
            0,
            2,
            0,
            2,
            15,
            0x8003,
            16,
            0x8002,
            (-32i16) as u16,
            3,
        ]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect();
        let mut pages = vec![0; 162];
        let mut paper = vec![0; 36];
        let fill = |dst: &mut [u8], words: &[u32]| {
            for (slot, value) in dst.chunks_exact_mut(4).zip(words) {
                slot.copy_from_slice(&value.to_be_bytes());
            }
        };
        fill(&mut pages, &[3, 16, 2]);
        fill(&mut paper, &[3, 12, 2, 0, 0x10010, 1, 0x10000, 2, 0x10000]);
        for (at, i) in [(12, 0), (96, 1), (146, 2)] {
            fill(&mut pages[at..], &[i, 0x10000, 2 * i, (2 * i + 1).min(4)]);
        }
        for (name, bytes) in [
            ("/LineMark", line),
            ("/PageMark", pages),
            ("/PaperMark", paper),
        ] {
            doc.push_raw_stream(RawStream::new(name, bytes));
        }
        doc
    }

    #[test]
    fn sheet_requires_unique_linked_anchors_exact_coverage_and_current_text() {
        let mut doc = diagram([0, 1]);
        assert!(sheet_anchors(&doc, 2).is_some());
        assert!(sheet_anchors(&diagram([0, 0]), 2).is_none());
        assert!(sheet_anchors(&diagram([0, 2]), 2).is_none());
        assert!(sheet_anchors(&doc, 3).is_none());
        for (stream, at) in [(0, 21), (0, 27), (1, 27), (1, 107), (2, 19)] {
            doc.raw_streams[stream].bytes[at] ^= 1;
            assert!(sheet_anchors(&doc, 2).is_none());
            doc.raw_streams[stream].bytes[at] ^= 1;
        }
        doc.blocks = Document::from_plain_text("AC").blocks;
        assert!(sheet_anchors(&doc, 2).is_none());
    }
}
