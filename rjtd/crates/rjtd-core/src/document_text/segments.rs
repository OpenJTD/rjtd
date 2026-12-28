//! Indexed payloads in older SsmgV.01 streams.
//! Each extent excludes the local style tail and storage padding.
use super::{DOCUMENT_TEXT_MAGIC, DocumentTextSourceSpan};

pub(super) mod write;

const BLOCK: usize = 256;
const START: usize = 20;

fn word(bytes: &[u8], offset: usize) -> Option<usize> {
    let field = bytes.get(offset..)?.first_chunk::<4>()?;
    usize::try_from(u32::from_be_bytes(*field)).ok()
}

struct Segment<'a> {
    id: usize,
    start: usize,
    len: usize,
    indices: &'a [[u8; 4]],
}

impl Segment<'_> {
    fn blocks(&self) -> impl Iterator<Item = usize> + '_ {
        self.indices.iter().map(|b| u32::from_be_bytes(*b) as usize)
    }

    fn contiguous(&self) -> bool {
        self.blocks()
            .enumerate()
            .all(|(i, block)| block == (self.start - START) / BLOCK + i)
    }
}

// The directory is terminal. Verify every reference before trusting even one
// extent, including the blocks occupied solely by local styles or padding.
fn allocations(bytes: &[u8], limit: usize) -> Option<Vec<Segment<'_>>> {
    if !bytes.starts_with(DOCUMENT_TEXT_MAGIC) || word(bytes, 12)? != BLOCK {
        return None;
    }
    let count = word(bytes, 8)?;
    let blocks = word(bytes, 16)?;
    let table = START.checked_add(blocks.checked_mul(BLOCK)?)?;
    let mut directory = bytes.get(table..)?;
    if count == 0 || count > limit || count > directory.len() / 20 {
        return None;
    }
    let mut entries: Vec<Segment<'_>> = Vec::with_capacity(count);
    let mut used = vec![false; blocks];
    for _ in 0..count {
        let id = word(directory, 0)?;
        let len = word(directory, 8)?;
        let allocated = word(directory, 12)?;
        if entries.last().is_some_and(|e| e.id >= id)
            || word(directory, 4)? != 0
            || allocated != len.div_ceil(BLOCK)
            || word(directory, 16)? != allocated
            || allocated > blocks
        {
            return None;
        }
        let raw = directory.get(20..)?.get(..allocated * 4)?;
        let indices = raw.as_chunks::<4>().0;
        for index in indices {
            let slot = used.get_mut(u32::from_be_bytes(*index) as usize)?;
            if std::mem::replace(slot, true) {
                return None;
            }
        }
        let first = indices
            .first()
            .map_or(0, |b| u32::from_be_bytes(*b) as usize);
        entries.push(Segment {
            id,
            start: START + first * BLOCK,
            len,
            indices,
        });
        directory = directory.get(20 + raw.len()..)?;
    }
    (directory == [0; 4] && used.iter().all(|b| *b)).then_some(entries)
}

// The layout-box and style profiles still require single physical extents.
fn directory(bytes: &[u8], limit: usize) -> Option<Vec<Segment<'_>>> {
    let entries = allocations(bytes, limit)?;
    entries.iter().all(Segment::contiguous).then_some(entries)
}

// The header and index count fix the terminal index position independently
// of any allocation we are about to trust. Do not search the body for magic.
fn qlst_index(bytes: &[u8]) -> Option<(usize, usize)> {
    if !bytes.starts_with(DOCUMENT_TEXT_MAGIC) || word(bytes, 12)? != BLOCK {
        return None;
    }
    let count = word(bytes, 8)?.checked_sub(1)?;
    let blocks = word(bytes, 16)?;
    if count == 0 || count >= blocks {
        return None;
    }
    let index_len = count.checked_mul(8)?.checked_add(16)?;
    let first = blocks.checked_sub(index_len.div_ceil(BLOCK))?;
    let start = START.checked_add(first.checked_mul(BLOCK)?)?;
    let index = bytes.get(start..)?;
    (index.get(..8)? == b"QLSTV.01" && word(index, 8)? == count).then_some((count, start))
}

fn qlst_directory(bytes: &[u8], count: usize, start: usize) -> Option<Vec<Segment<'_>>> {
    let entries = allocations(bytes, count + 1)?;
    let head = entries.first()?;
    (head.id == 0 && head.contiguous() && head.start == start && head.len == 16 + count * 8)
        .then_some(entries)
}

// Only an independently located index can disqualify marker recovery.
pub(super) fn invalid_qlst_allocation(bytes: &[u8]) -> bool {
    qlst_index(bytes).is_some_and(|(count, start)| qlst_directory(bytes, count, start).is_none())
}

fn qlst_segments(bytes: &[u8]) -> Option<Vec<(Segment<'_>, usize)>> {
    let (count, start) = qlst_index(bytes)?;
    let entries = qlst_directory(bytes, count, start)?;
    let index = bytes.get(start..)?;
    // The final word is opaque and has only been observed below N.
    if word(index, 12 + count * 8)? >= count {
        return None;
    }
    let mut parts = Vec::with_capacity(count);
    for (id, item) in entries.into_iter().enumerate().skip(1) {
        let units = word(index, 4 + id * 8)?;
        if units == 0 || units > item.len / 2 || word(index, 8 + id * 8)? != id || item.id != id {
            return None;
        }
        parts.push((item, units));
    }
    Some(parts)
}

/// Physical UTF-16 ranges in logical QLST order. One body part may occupy
/// several ranges in any physical order. No range includes a local style
/// trailer or padding. Do not scan either half of a split token in isolation.
pub fn document_text_qlst_spans(bytes: &[u8]) -> Option<Vec<DocumentTextSourceSpan>> {
    let parts = qlst_segments(bytes)?;
    let mut spans: Vec<DocumentTextSourceSpan> = Vec::with_capacity(parts.len());
    for (item, mut units) in parts {
        let first = spans.len();
        for block in item.blocks() {
            if units == 0 {
                break;
            }
            let start = (START + block * BLOCK) / 2;
            let take = units.min(BLOCK / 2);
            // Coalesce adjacent blocks only inside this logical part.
            if spans.len() > first && spans.last()?.unit_end() == start {
                let previous = spans.last_mut()?;
                *previous = DocumentTextSourceSpan::new(previous.unit_start(), start + take);
            } else {
                spans.push(DocumentTextSourceSpan::new(start, start + take));
            }
            units -= take;
        }
    }
    Some(spans)
}

// Resolving style offsets requires complete, ordered, physical parts including
// their tails. Never use the first fragment to address a disjoint style run.
pub(super) fn qlst_parts(bytes: &[u8]) -> Option<Vec<(DocumentTextSourceSpan, usize)>> {
    let parts = qlst_segments(bytes)?;
    if !parts.is_sorted_by_key(|(part, _)| part.start) {
        return None;
    }
    parts
        .into_iter()
        .map(|(part, units)| {
            let start = part.start / 2;
            part.contiguous().then(|| {
                (
                    DocumentTextSourceSpan::new(start, start + units),
                    part.start + part.len,
                )
            })
        })
        .collect()
}

/// Frame IDs and bounded TextV.01 bodies in the contiguous LayoutBoxText
/// profile. A zero-length directory entry has no text payload.
pub fn layout_box_text_spans(
    bytes: &[u8],
    frame_count: usize,
) -> Option<Vec<(u16, Option<DocumentTextSourceSpan>)>> {
    Some(
        layout_box_parts(bytes, frame_count)?
            .into_iter()
            .map(|p| (p.id, p.body))
            .collect(),
    )
}

pub(super) struct BoxPart {
    id: u16,
    pub(super) body: Option<DocumentTextSourceSpan>,
    pub(super) end: usize,
}

pub(super) fn layout_box_parts(bytes: &[u8], frame_count: usize) -> Option<Vec<BoxPart>> {
    let entries = directory(bytes, frame_count.min(usize::from(u16::MAX)))?;
    if entries.len() != frame_count {
        return None;
    }
    entries
        .iter()
        .map(|item| {
            let id = u16::try_from(item.id).ok()?;
            if item.len == 0 {
                return Some(BoxPart {
                    id,
                    body: None,
                    end: item.start,
                });
            }
            let part = bytes.get(item.start..item.start + item.len)?;
            if part.get(..8)? != super::TEXT_SEGMENT_NAME {
                return None;
            }
            let units = word(part, 8)?;
            if units > part.get(12..)?.len() / 2 {
                return None;
            }
            let start = (item.start + 12) / 2;
            Some(BoxPart {
                id,
                body: Some(DocumentTextSourceSpan::new(start, start + units)),
                end: item.start + item.len,
            })
        })
        .collect()
}

/// Match text style numbers with physical 5555 record offsets. Reserved
/// numbers can precede later user-defined styles.
/// This profile has two parallel name indexes, one keyed by segment ID
/// and one by style number. Neither storage order nor an offset scan alone
/// establishes the number used in a paragraph header.
pub fn text_layout_style_offsets(bytes: &[u8]) -> Option<Vec<(u16, usize)>> {
    style_offsets(bytes, 0x5555)
}

/// Page layout styles have the same two indexes as text layout styles,
/// with a distinct record class and an independent number space.
pub fn page_layout_style_offsets(bytes: &[u8]) -> Option<Vec<(u16, usize)>> {
    style_offsets(bytes, 0x4444)
}

fn style_offsets(bytes: &[u8], class: usize) -> Option<Vec<(u16, usize)>> {
    fn take16(cursor: &mut &[u8]) -> Option<usize> {
        let (head, tail) = cursor.split_first_chunk::<2>()?;
        *cursor = tail;
        Some(usize::from(u16::from_be_bytes(*head)))
    }

    let entries = directory(bytes, usize::from(u16::MAX) + 3)?;
    let [by_id, by_number, items @ .., end] = entries.as_slice() else {
        return None;
    };
    if by_id.id != 1 || by_number.id != 2 || end.id != 0xffff_fffe || end.len != 4 {
        return None;
    }
    let data = |e: &Segment| bytes.get(e.start..e.start + e.len);
    let mut ids = data(by_id)?;
    let mut numbers = data(by_number)?;
    if take16(&mut ids)? != items.len() || take16(&mut numbers)? != items.len() {
        return None;
    }
    let mut offsets = Vec::with_capacity(items.len());
    let mut seen = std::collections::BTreeSet::new();
    for entry in items {
        let n = take16(&mut ids)?;
        if n < 2 || take16(&mut numbers)? != n {
            return None;
        }
        let (name, tail) = ids.split_at_checked(n * 2)?;
        numbers = numbers.strip_prefix(name)?;
        ids = tail.get(4..)?;
        let number = u16::try_from(take16(&mut numbers)?).ok()?;
        if !name.ends_with(&[0, 0])
            || word(tail, 0)? != entry.id
            || number == 0
            || !seen.insert(number)
        {
            return None;
        }
        let mut record = data(entry)?;
        if take16(&mut record)? != class
            || take16(&mut record)? != record.len()
            || take16(&mut record)? != n
            || !record.starts_with(name)
            || !record.ends_with(&[0xff, 0xff, 0, 0])
        {
            return None;
        }
        offsets.push((number, entry.start));
    }
    (ids.is_empty() && numbers.is_empty()).then_some(offsets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document_text::{
        extract_document_text, map_document_text, parse_document_text_row_headers,
    };

    fn segmented(a: &[u16], b: &[u16]) -> Vec<u8> {
        indexed(&[a, b], 0)
    }

    /// Synthetic parts with a false text marker in every local style tail.
    fn indexed(parts: &[&[u16]], last: u32) -> Vec<u8> {
        let count = parts.len() as u32;
        let mut index = vec![count];
        index.extend((1..).zip(parts).flat_map(|(id, w)| [w.len() as u32, id]));
        index.push(last);
        let index_len = 8 + 4 * index.len();
        let index_blocks = index_len.div_ceil(BLOCK) as u32;
        let blocks = |w: &[u16]| (2 * w.len() + 6).div_ceil(BLOCK) as u32;
        let body_blocks: u32 = parts.iter().map(|w| blocks(w)).sum();

        let mut data = b"SsmgV.01".to_vec();
        for v in [count + 1, BLOCK as u32, body_blocks + index_blocks] {
            data.extend(v.to_be_bytes());
        }
        for w in parts {
            let next = data.len() + blocks(w) as usize * BLOCK;
            data.extend(w.iter().chain(&[0, 31, 88]).flat_map(|u| u.to_be_bytes()));
            assert!(data.len() <= next);
            data.resize(next, 0);
        }
        data.extend(b"QLSTV.01");
        data.extend(index.iter().flat_map(|v| v.to_be_bytes()));
        data.resize(START + (body_blocks + index_blocks) as usize * BLOCK, 0);

        let mut directory = vec![0, 0, index_len as u32, index_blocks, index_blocks];
        directory.extend(body_blocks..body_blocks + index_blocks);
        let mut first = 0;
        for (id, w) in (1..).zip(parts) {
            let n = blocks(w);
            directory.extend([id, 0, 2 * w.len() as u32 + 6, n, n]);
            directory.extend(first..first + n);
            first += n;
        }
        directory.push(0);
        data.extend(directory.iter().flat_map(|v| v.to_be_bytes()));
        data
    }

    mod fragments;

    #[test]
    fn index_of_one_or_more_blocks_gives_every_part_in_order() {
        for (count, index_blocks) in [
            (2, 1),
            (3, 1),
            (30, 1),
            (31, 2),
            (62, 2),
            (63, 3),
            (1000, 32),
        ] {
            let texts: Vec<Vec<u16>> = (1..=count)
                .map(|id| format!("part {id}.").encode_utf16().collect())
                .collect();
            let parts: Vec<&[u16]> = texts.iter().map(Vec::as_slice).collect();
            let data = indexed(&parts, count as u32 - 1);
            assert_eq!(word(&data, 16), Some(count + index_blocks));
            let spans = document_text_qlst_spans(&data).unwrap();
            assert_eq!(spans.len(), count);
            for (i, (span, text)) in spans.iter().zip(&texts).enumerate() {
                let start = (START + i * BLOCK) / 2;
                assert_eq!(
                    (span.unit_start(), span.unit_end()),
                    (start, start + text.len())
                );
            }
            assert_eq!(
                extract_document_text(&data),
                String::from_utf16(&texts.concat()).unwrap()
            );
            assert_eq!(map_document_text(&data).entries().len(), count);

            // The last ID, which is in the last block of the index.
            let mut bad = data.clone();
            let at = START + count * BLOCK + 12 + 8 * count - 1;
            bad[at] ^= 1;
            assert!(document_text_qlst_spans(&bad).is_none(), "{count}");

            // The storage blocks of the index must be contiguous.
            let directory = START + (count + index_blocks) * BLOCK;
            for i in 1..index_blocks {
                let mut bad = data.clone();
                let at = directory + 20 + 4 * i;
                bad[at..at + 4].copy_from_slice(&(count as u32).to_be_bytes());
                assert!(document_text_qlst_spans(&bad).is_none(), "{count} {i}");
            }
        }
    }

    #[test]
    fn final_index_word_must_be_below_the_part_count() {
        let parts: [&[u16]; 4] = [&[65], &[66], &[67], &[68]];
        for last in 0..4 {
            assert_eq!(extract_document_text(&indexed(&parts, last)), "ABCD");
        }
        for last in [4, 5, 0x0100_0000, u32::MAX] {
            assert!(document_text_qlst_spans(&indexed(&parts, last)).is_none());
        }
    }

    #[test]
    fn wrong_chunk_count_is_rejected() {
        let mut data = indexed(&[&[65], &[66], &[67]], 2);
        for count in [3u32, 5, u32::MAX] {
            data[8..12].copy_from_slice(&count.to_be_bytes());
            assert!(document_text_qlst_spans(&data).is_none(), "{count}");
        }
    }

    #[test]
    fn one_indexed_body_keeps_a_markerless_title_and_excludes_tail_markers() {
        let title = "表題𠮷\n";
        let mut words = title.encode_utf16().collect::<Vec<_>>();
        let row_start = START + 2 * words.len();
        // A framed row separates a markerless heading from its first cell.
        words.extend([
            0x1c, 0x10, 19, 0, 0x8f, 7, 1, 0, 0, 0, 0, 0, 0, 0xffff, 0, 19, 0, 0x10, 0x1f,
        ]);
        words.extend("本文".encode_utf16());
        let mut data = vec![0; START + BLOCK * 2];
        data[..8].copy_from_slice(DOCUMENT_TEXT_MAGIC);
        data[8..20].copy_from_slice(&[0, 0, 0, 2, 0, 0, 1, 0, 0, 0, 0, 2]);
        for (i, w) in words.iter().chain(&[0, 31, 88]).enumerate() {
            data[START + i * 2..START + i * 2 + 2].copy_from_slice(&w.to_be_bytes());
        }
        let index = START + BLOCK;
        data[index..index + 8].copy_from_slice(b"QLSTV.01");
        let n = words.len() as u32;
        for (i, v) in [1, n, 1, 0].into_iter().enumerate() {
            data[index + 8 + i * 4..index + 12 + i * 4].copy_from_slice(&v.to_be_bytes());
        }
        for v in [0, 0, 24, 1, 1, 1, 1, 0, n * 2 + 6, 1, 1, 0, 0] {
            data.extend(v.to_be_bytes());
        }
        assert_eq!(extract_document_text(&data), format!("{title}本文"));
        let map = map_document_text(&data);
        assert_eq!(map.records().len(), 1);
        assert_eq!(map.records()[0].source_span().byte_start(), row_start);
        assert_eq!(map.entries().len(), 3);
        assert_eq!(map.entries()[0].byte_start(), START);
        assert_eq!(map.entries()[0].byte_end(), row_start);
        assert_eq!(map.entries()[2].text(), "本文");
        assert_eq!(map.entries()[2].byte_end(), START + 2 * words.len());
        for bad in [
            index,
            index + 11,
            index + 15,
            index + 19,
            START + 2 * BLOCK + 23,
        ] {
            let mut wrong = data.clone();
            wrong[bad] = 0xff;
            assert!(document_text_qlst_spans(&wrong).is_none());
            assert!(!extract_document_text(&wrong).contains("表題"));
        }
    }

    #[test]
    fn qlst_styles_use_physical_offsets_and_restart_at_each_part() {
        use crate::document_text::{DocumentTextStyleResolver, DocumentTextStyleTypedValue};
        let mut b = segmented(&[65], &[66, 67]);
        let tail = START + 2;
        let second = START + BLOCK + 4;
        let directory = START + 3 * BLOCK;
        b[tail..tail + 7].copy_from_slice(&[0xfe, 2, 2, 1, 167, 0xff, 0]);
        b[second..second + 5].copy_from_slice(&[0, 0, 0, 0, 2]);
        for offset in [directory + 32, directory + 56] {
            b[offset..offset + 4].copy_from_slice(&9u32.to_be_bytes());
        }
        let resolve = DocumentTextStyleResolver::from_qlst_bytes;
        let r = resolve(&b).unwrap();
        let a = START / 2;
        let z = (START + BLOCK) / 2;
        assert_eq!(r.style_start(), tail);
        assert_eq!(r.content_unit_count(), 3);
        assert_eq!(r.event_count(), 2);
        assert_eq!(
            r.style_at_unit(a).unwrap().value(2),
            Some(DocumentTextStyleTypedValue::U16(423))
        );
        assert_eq!(r.style_at_unit(a + 1), None);
        assert_eq!(r.uniform_optional_value_in_range(z, z + 2, 2), Some(None));
        assert_eq!(r.uniform_optional_value_in_range(a, z + 1, 3), None);
        assert_eq!(r.style_at_unit(z + 2), None);
        for (offset, value) in [
            (tail + 5, 0),
            (second + 4, 1),
            (second + 4, 3),
            (directory + 35, 8),
            (directory + 59, 10),
        ] {
            let mut bad = b.clone();
            bad[offset] = value;
            assert!(resolve(&bad).is_none());
            assert!(document_text_qlst_spans(&bad).is_some());
        }
    }

    #[test]
    fn recorded_style_needs_both_names_and_the_number_to_match() {
        let mut b = vec![0; START + 4 * BLOCK];
        b[..8].copy_from_slice(b"SsmgV.01");
        b[8..START].copy_from_slice(&[0, 0, 0, 4, 0, 0, 1, 0, 0, 0, 0, 4]);
        let record = START + BLOCK;
        let ids = record + BLOCK;
        let numbers = ids + BLOCK;
        b[ids..ids + 12].copy_from_slice(&[0, 1, 0, 2, 0, 65, 0, 0, 0, 0, 0, 3]);
        b[numbers..numbers + 10].copy_from_slice(&[0, 1, 0, 2, 0, 65, 0, 0, 0, 1]);
        b[record..record + 14]
            .copy_from_slice(&[0x55, 0x55, 0, 10, 0, 2, 0, 65, 0, 0, 255, 255, 0, 0]);
        for (id, len, block) in [(1u32, 12, 2), (2, 10, 3), (3, 14, 1), (0xffff_fffe, 4, 0)] {
            for v in [id, 0, len, 1, 1, block] {
                b.extend(v.to_be_bytes());
            }
        }
        b.extend([0; 4]);
        assert_eq!(text_layout_style_offsets(&b), Some(vec![(1, record)]));
        assert!(page_layout_style_offsets(&b).is_none());
        let mut page = b.clone();
        page[record..record + 2].copy_from_slice(&0x4444_u16.to_be_bytes());
        assert_eq!(page_layout_style_offsets(&page), Some(vec![(1, record)]));
        assert!(text_layout_style_offsets(&page).is_none());
        let mut reserved = b.clone();
        reserved[numbers + 8..numbers + 10].copy_from_slice(&0xfffd_u16.to_be_bytes());
        assert_eq!(
            text_layout_style_offsets(&reserved),
            Some(vec![(0xfffd, record)])
        );
        for i in [
            ids + 11,
            numbers + 9,
            numbers + 5,
            record + 7,
            record + 3,
            record + 11,
            b.len() - 1,
        ] {
            let mut damaged = b.clone();
            damaged[i] ^= 1;
            assert!(text_layout_style_offsets(&damaged).is_none(), "{i}");
        }
        assert!(text_layout_style_offsets(&b[..b.len() - 1]).is_none());
    }

    #[test]
    fn box_directory_uses_frame_ids_and_preserves_empty_entries() {
        let table = START + 2 * BLOCK;
        let mut bytes = vec![0; table];
        bytes[..8].copy_from_slice(b"SsmgV.01");
        bytes[8..20].copy_from_slice(&[0, 0, 0, 3, 0, 0, 1, 0, 0, 0, 0, 2]);
        for offset in [START, START + BLOCK] {
            bytes[offset..offset + 8].copy_from_slice(b"TextV.01");
            bytes[offset + 11] = 1;
            bytes[offset + 13] = 65;
        }
        // The directory lists IDs in order, but the blocks are reversed.
        for v in [2u32, 0, 14, 1, 1, 1, 7, 0, 0, 0, 0, 9, 0, 14, 1, 1, 0, 0] {
            bytes.extend(v.to_be_bytes());
        }
        assert_eq!(
            layout_box_text_spans(&bytes, 3).unwrap(),
            [
                (2, Some(DocumentTextSourceSpan::new(144, 145))),
                (7, None),
                (9, Some(DocumentTextSourceSpan::new(16, 17))),
            ]
        );
        assert!(layout_box_text_spans(&bytes, 2).is_none());
        use crate::document_text::{DocumentTextStyleResolver, DocumentTextStyleTypedValue};
        let resolve = |b: &[u8]| DocumentTextStyleResolver::from_layout_box_bytes(b, 3);
        assert!(resolve(&bytes).is_none());
        let mut with_styles = bytes.clone();
        for (offset, value, entry) in [(START, 1, table + 44), (START + BLOCK, 2, table)] {
            with_styles[offset + 14..offset + 21].copy_from_slice(&[0xfe, 2, 2, 1, value, 255, 0]);
            with_styles[entry + 11] = 21;
        }
        let resolver = resolve(&with_styles).unwrap();
        for (unit, size) in [(16, 257), (144, 258)] {
            assert_eq!(
                resolver.style_at_unit(unit).unwrap().value(2),
                Some(DocumentTextStyleTypedValue::U16(size))
            );
            assert!(resolver.style_at_unit(unit + 1).is_none());
        }
        with_styles[START + 20] = 1;
        assert!(resolve(&with_styles).is_none());
        assert!(layout_box_text_spans(&with_styles, 3).is_some());
        for (offset, value) in [
            (START, 0),
            (START + 11, 2),
            (table + 23, 0),
            (table + 27, 2),
        ] {
            let mut bad = bytes.clone();
            bad[offset] = value;
            assert!(layout_box_text_spans(&bad, 3).is_none());
        }
    }

    #[test]
    fn preserves_physical_offsets_across_a_split_text_run() {
        let data = segmented(&[65, 66], &[0xd83d, 0xde00, 67]);
        assert_eq!(extract_document_text(&data), "AB😀C");
        let map = map_document_text(&data);
        assert_eq!(map.entries().len(), 2);
        assert!(map.content_span().is_none());
        for (entry, start, text) in [(0, 10, "AB"), (1, 138, "😀C")] {
            let item = &map.entries()[entry];
            assert_eq!((item.unit_start(), item.text()), (start, text));
            assert_eq!(item.unit_end(), start + text.encode_utf16().count());
        }
    }

    #[test]
    fn a_nonzero_index_tail_does_not_extend_the_last_payload() {
        let mut data = segmented(&[65], &[66]);
        let end = START + 2 * BLOCK + 32;
        data[end - 1] = 1;
        assert_eq!(extract_document_text(&data), "AB");
        data[end - 1] = 2;
        assert!(document_text_qlst_spans(&data).is_none());
    }

    #[test]
    fn rejects_missing_or_inconsistent_directory_fields() {
        let data = segmented(&[65], &[66]);
        assert_eq!(document_text_qlst_spans(&data).unwrap().len(), 2);
        for i in 0..data.len() {
            assert!(document_text_qlst_spans(&data[..i]).is_none());
        }
        let table = START + 3 * BLOCK;
        for off in [
            8,
            12,
            16,
            START + 2 * BLOCK + 8,
            START + 2 * BLOCK + 12,
            START + 2 * BLOCK + 24,
            table + 20,
            table + 32,
            table + 44,
            table + 68,
            table + 72,
        ] {
            let mut bad = data.clone();
            bad[off..off + 4].fill(255);
            assert!(document_text_qlst_spans(&bad).is_none());
        }
    }

    #[test]
    fn indexed_seams_keep_ruby_context_and_hide_both_style_tails() {
        let units = [28, 1, 7, 0, 0, 3, 29, 65, 30, 5, 0, 1, 31, 66];
        for seam in [1, 3, 6, 9, 11, 13] {
            let data = segmented(&units[..seam], &units[seam..]);
            assert_eq!(extract_document_text(&data), "AB");
            let map = map_document_text(&data);
            let inline = map.entries().iter().find(|e| e.text() == "A").unwrap();
            assert_eq!(
                inline.unit_start(),
                if seam <= 6 { 138 + 6 - seam } else { 16 }
            );
            assert_eq!(inline.unit_end(), inline.unit_start() + 3);
        }
    }

    #[test]
    fn split_frames_stay_opaque_without_a_false_contiguous_record() {
        let data = segmented(
            &[65, 28, 48, 12, 0, 1, 65],
            &[66, 0, 12, 0, 48, 31, 66, 28, 32, 7, 7, 0, 32, 31, 67],
        );
        assert_eq!(extract_document_text(&data), "ABC");
        let map = map_document_text(&data);
        assert_eq!(map.records().len(), 1);
        assert_eq!(map.records()[0].source_span().unit_start(), 145);
        assert!(parse_document_text_row_headers(&data).is_empty());
    }

    #[test]
    fn split_inline_values_or_surrogates_do_not_create_false_source_spans() {
        for (left, right) in [
            (&[65, 0xd83d][..], &[0xde00, 66][..]),
            (
                &[28, 1, 7, 0, 0, 3, 29, 65][..],
                &[66, 30, 5, 0, 1, 31, 67][..],
            ),
        ] {
            let bytes = segmented(left, right);
            assert!(document_text_qlst_spans(&bytes).is_some());
            assert!(
                map_document_text(&bytes)
                    .entries()
                    .iter()
                    .all(|e| e.text() != "AB" && e.text() != "A😀B")
            );
        }
    }
}
