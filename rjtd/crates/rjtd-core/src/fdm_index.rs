//! Candidate row boundaries shared by FDM diagnostics and document loading.
//! A directory entry contains a vector base and a row count. The ordinal is
//! only a group identifier until the model checks it against a frame anchor.

pub const FDM_INDEX_ENTRY_BYTES: usize = 22;
pub const FDM_INDEX_HEADER_BYTES: usize = 20;
const SIGNATURE: &[u8] = &[3, 11, 0, 1];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FdmIndexEntry {
    pub row_index: usize,
    pub index_offset: usize,
    pub row: [u8; FDM_INDEX_ENTRY_BYTES],
    pub group_slot: Option<(u16, u16)>,
    pub vector_offset: usize,
    pub kind: u16,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub valid_vector_offset: bool,
}

pub fn fdm_index_header_bytes(bytes: &[u8]) -> usize {
    if bytes.starts_with(SIGNATURE) && bytes.len() >= 6 {
        let groups = u16::from_be_bytes([bytes[4], bytes[5]]);
        if groups > 2 {
            return 8 + 6 * usize::from(groups);
        }
    }
    FDM_INDEX_HEADER_BYTES
}

pub fn fdm_index_declared_count(bytes: &[u8]) -> Option<usize> {
    let header = fdm_index_header_bytes(bytes);
    let directory = bytes.get(8..header)?;
    if header == FDM_INDEX_HEADER_BYTES {
        return Some(usize::from(u16::from_be_bytes([bytes[18], bytes[19]])));
    }
    directory
        .as_chunks::<6>()
        .0
        .iter()
        .try_fold(0usize, |sum, d| {
            sum.checked_add(usize::from(u16::from_be_bytes([d[4], d[5]])))
        })
}

fn entry(
    row: &[u8; 22],
    index_offset: usize,
    row_index: usize,
    vector_len: usize,
) -> FdmIndexEntry {
    let coord = |i: usize| i32::from_be_bytes([row[i], row[i + 1], row[i + 2], row[i + 3]]);
    let vector_offset = u32::from_be_bytes([row[0], row[1], row[2], row[3]]) as usize;
    FdmIndexEntry {
        row_index,
        index_offset,
        row: *row,
        group_slot: None,
        vector_offset,
        kind: u16::from_be_bytes([row[4], row[5]]),
        left: coord(6),
        top: coord(10),
        right: coord(14),
        bottom: coord(18),
        valid_vector_offset: vector_offset < vector_len,
    }
}

pub fn parse_fdm_index_entries(bytes: &[u8], vector_len: usize) -> Vec<FdmIndexEntry> {
    let header = fdm_index_header_bytes(bytes);
    let Some(body) = bytes.get(header..) else {
        return Vec::new();
    };
    let (rows, tail) = body.as_chunks::<FDM_INDEX_ENTRY_BYTES>();
    let at = |i| entry(&rows[i], header + i * FDM_INDEX_ENTRY_BYTES, i, vector_len);
    if header == FDM_INDEX_HEADER_BYTES {
        // Preserve the flat diagnostic view, including post-declaration rows.
        return (0..rows.len()).map(at).collect();
    }
    if bytes[6..8] != [0, 0]
        || bytes[8..14] != [0; 6]
        || !tail.is_empty()
        || fdm_index_declared_count(bytes) != Some(rows.len())
    {
        return Vec::new();
    }
    let (groups, _) = bytes[8..header].as_chunks::<6>();
    let base = |g: &[u8; 6]| u32::from_be_bytes([g[0], g[1], g[2], g[3]]) as usize;
    let mut out = Vec::with_capacity(rows.len());
    for (index, g) in groups.iter().enumerate() {
        let start = base(g);
        let end = groups.get(index + 1).map_or(vector_len, base);
        let count = u16::from_be_bytes([g[4], g[5]]);
        if start > end || end > vector_len || (start == end) != (count == 0) {
            return Vec::new();
        }
        for slot in 0..count {
            let mut e = at(out.len());
            // Mixed text indexes use a separate FDMText address space. Keep
            // their raw evidence and let the text parser validate those rows.
            if e.kind == 0x1400
                || e.vector_offset >= end - start
                || (slot == 0 && e.vector_offset != 0)
            {
                return Vec::new();
            }
            e.vector_offset += start;
            if out
                .last()
                .is_some_and(|prev: &FdmIndexEntry| prev.vector_offset >= e.vector_offset)
            {
                return Vec::new();
            }
            e.group_slot = Some((index as u16, slot));
            out.push(e);
        }
    }
    out
}

/// Grouped vector offsets are strictly increasing. Legacy flat indexes can
/// have aliases or be out of order, so retain the smallest higher offset.
pub fn fdm_vector_segment(
    entry: &FdmIndexEntry,
    entries: &[FdmIndexEntry],
    vector_stream: &[u8],
) -> std::ops::Range<usize> {
    let start = entry.vector_offset.min(vector_stream.len());
    let end = if entry.group_slot.is_some() {
        entries.get(entry.row_index + 1).map(|e| e.vector_offset)
    } else {
        entries
            .iter()
            .map(|e| e.vector_offset)
            .filter(|&off| off > start && off <= vector_stream.len())
            .min()
    };
    start..end.unwrap_or(vector_stream.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn grouped() -> Vec<u8> {
        let mut buf = vec![3, 11, 0, 1, 0, 4, 0, 0];
        for (base, count) in [(0u32, 0u16), (0, 1), (32, 0), (32, 2)] {
            buf.extend(base.to_be_bytes());
            buf.extend(count.to_be_bytes());
        }
        for offset in [0u32, 0, 32] {
            buf.extend(offset.to_be_bytes());
            buf.extend([1, 0]);
            buf.extend((-4i32).to_be_bytes());
            buf.extend([0; 12]);
        }
        buf
    }

    #[test]
    fn grouped_fdm_index_resolves_local_offsets_and_empty_groups() {
        let buf = grouped();
        let rows = parse_fdm_index_entries(&buf, 96);
        assert_eq!(fdm_index_declared_count(&buf), Some(3));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].group_slot, Some((3, 0)));
        assert_eq!(rows[1].index_offset, 54);
        assert_eq!(rows[1].left, -4);
        assert_eq!(rows[1].row[..4], [0; 4]);
        assert_eq!(fdm_vector_segment(&rows[1], &rows, &[0; 96]), 32..64);
        assert_eq!(fdm_vector_segment(&rows[2], &rows, &[0; 96]), 64..96);
    }

    #[test]
    fn grouped_fdm_index_rejects_truncation_overlap_mixed_and_stray_offsets() {
        let buf = grouped();
        for at in 0..buf.len() {
            assert!(parse_fdm_index_entries(&buf[..at], 96).is_empty());
        }
        for (at, b) in [
            (7, 1),
            (13, 1),
            (19, 2),
            (23, 33),
            (26, 255),
            (35, 1),
            (58, 0x14),
            (79, 0),
            (79, 64),
        ] {
            let mut bad = buf.clone();
            bad[at] = b;
            assert!(parse_fdm_index_entries(&bad, 96).is_empty(), "at {at}");
        }
        assert!(parse_fdm_index_entries(&buf, 64).is_empty());
        let mut extra = buf;
        extra.push(0);
        assert!(parse_fdm_index_entries(&extra, 96).is_empty());
    }
}
