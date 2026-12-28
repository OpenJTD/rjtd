//! Conservative, allocation-preserving patches. No CFB writer/reallocation is used.
use super::*;
use std::ops::Range;

#[derive(Clone, PartialEq, Eq)]
pub struct CfbStreamPatch {
    bytes: Vec<u8>,
    patched_ranges: Vec<Range<usize>>,
}

impl CfbStreamPatch {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
    /// Physical file ranges authorized by the patch, including unchanged bytes
    /// when an expected byte equals its replacement.
    pub fn patched_ranges(&self) -> &[Range<usize>] {
        &self.patched_ranges
    }
}

impl std::fmt::Debug for CfbStreamPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CfbStreamPatch")
            .field("byte_len", &self.bytes.len())
            .field("patched_ranges", &self.patched_ranges)
            .finish()
    }
}

/// Replaces an equal-sized logical byte range in a strict CFB stream by ID.
///
/// This is a container operation, not a JTD semantic edit. It preserves every
/// byte outside the returned physical ranges, including directory metadata and
/// padding. Damaged chains, shared stream allocations and metadata overlap are
/// rejected. `max_output_bytes` bounds the output file allocation; callers must
/// also account for CFB inspection overhead and their already allocated inputs.
pub fn patch_cfb_stream_by_id_with_limit(
    data: &[u8],
    directory_id: usize,
    offset: usize,
    expected: &[u8],
    replacement: &[u8],
    max_output_bytes: usize,
) -> Result<CfbStreamPatch> {
    if data.len() > max_output_bytes {
        return Err(Error::ResourceLimit {
            resource: "CFB patch output bytes",
            limit: max_output_bytes,
            actual: data.len(),
        });
    }
    if expected.len() != replacement.len() || expected.is_empty() {
        return Err(Error::Unsupported("empty or length-changing CFB patches"));
    }
    // The existing path reader's `open_cfb` uses the library's default
    // permissive mode; writing requires its actual strict validation mode.
    cfb::CompoundFile::open_strict(Cursor::new(data.to_vec())).map_err(|error| {
        Error::InvalidData(format!("CFB patch strict validation failed: {error}"))
    })?;
    let compound = LenientCfb::open(data)?;
    let target = compound
        .entries
        .get(directory_id)
        .filter(|e| e.object_type == CfbObjectType::Stream)
        .ok_or_else(|| Error::NotFound(format!("stream directory ID {directory_id}")))?;
    let end = offset
        .checked_add(expected.len())
        .filter(|end| *end as u64 <= target.size)
        .ok_or_else(|| Error::InvalidData("CFB patch range exceeds stream".into()))?;
    let mut streams = validate_stream_ranges(&compound)?;
    let target_ranges = streams
        .remove(&directory_id)
        .ok_or_else(|| Error::NotFound(format!("stream directory ID {directory_id}")))?;
    let mut logical = 0;
    let mut patched_ranges = Vec::new();
    let mut checked = 0;
    for range in target_ranges {
        let from = offset.max(logical);
        let to = end.min(logical + range.len());
        if from < to {
            let physical = range.start + from - logical..range.start + to - logical;
            let next = checked + physical.len();
            if data[physical.clone()] != expected[checked..next] {
                return Err(Error::InvalidData(
                    "CFB patch expected bytes do not match original".into(),
                ));
            }
            patched_ranges.push(physical);
            checked = next;
        }
        logical += range.len();
    }
    if checked != expected.len() {
        return Err(Error::InvalidData(
            "CFB patch range could not be mapped".into(),
        ));
    }
    let mut bytes = data.to_vec();
    let mut copied = 0;
    for range in &patched_ranges {
        let next = copied + range.len();
        bytes[range.clone()].copy_from_slice(&replacement[copied..next]);
        copied = next;
    }
    Ok(CfbStreamPatch {
        bytes,
        patched_ranges,
    })
}

// Check every allocation once. A resize can reuse sectors from any stream,
// so overlap between two otherwise untouched entries must also be rejected.
pub(super) fn validate_stream_ranges(
    compound: &LenientCfb,
) -> Result<std::collections::HashMap<usize, Vec<Range<usize>>>> {
    let root_chain = compound.stream_chain_at(StreamLocation::new(
        "/",
        compound.overview.root_size(),
        compound.overview.root_start_sector(),
        StreamStorage::Regular,
        compound.mini_stream_cutoff,
        compound.mini_stream.len(),
        compound.mini_fat.len(),
    ));
    require_complete_chain(&root_chain)?;
    let mut protected = compound
        .overview
        .fat_sector_ids()
        .iter()
        .copied()
        .collect::<HashSet<_>>();
    protected.extend(compound.overview.directory_chain().sectors());
    protected.extend(compound.overview.mini_fat_chain().sectors());
    // FAT/DIFAT sectors identify themselves using reserved FAT markers.
    protected.extend(
        compound.fat.iter().enumerate().filter_map(|(id, next)| {
            matches!(*next, 0xffff_fffc | 0xffff_fffd).then_some(id as u32)
        }),
    );
    for sector in root_chain.sectors() {
        if protected.contains(&sector.sector_id()) {
            return Err(Error::InvalidData(
                "CFB mini stream overlaps metadata".into(),
            ));
        }
    }
    protected.extend(root_chain.sectors().iter().map(|s| s.sector_id()));
    let mut streams = std::collections::HashMap::new();
    let mut used = vec![false; compound.data.len().div_ceil(64)];
    for (id, entry) in compound.entries.iter().enumerate() {
        if entry.object_type != CfbObjectType::Stream {
            continue;
        }
        let ranges = physical_stream_ranges(compound, entry, &root_chain, &protected)?;
        for range in &ranges {
            for block in &mut used[range.start / 64..range.end.div_ceil(64)] {
                if std::mem::replace(block, true) {
                    return Err(Error::InvalidData("CFB streams share an allocation".into()));
                }
            }
        }
        streams.insert(id, ranges);
    }
    Ok(streams)
}

fn require_complete_chain(chain: &StreamSectorChain) -> Result<()> {
    if chain.status() != StreamChainStatus::Complete
        || chain.sectors().len() as u64
            != chain.location().size().div_ceil(chain.sector_size() as u64)
    {
        return Err(Error::InvalidData(format!(
            "CFB allocation mismatch for {} ({} bytes, {} sectors of {} bytes, {:?})",
            chain.location().path(),
            chain.location().size(),
            chain.sectors().len(),
            chain.sector_size(),
            chain.status()
        )));
    }
    Ok(())
}

fn physical_stream_ranges(
    compound: &LenientCfb,
    entry: &LenientDirectoryEntry,
    root: &StreamSectorChain,
    protected: &HashSet<u32>,
) -> Result<Vec<Range<usize>>> {
    let chain = compound.stream_chain_at(compound.stream_location_for_entry(entry));
    require_complete_chain(&chain)?;
    let mut remaining = entry.size;
    let mut ranges = Vec::with_capacity(chain.sectors().len());
    for sector in chain.sectors() {
        let count = remaining.min(chain.sector_size() as u64) as usize;
        let physical = match chain.location().storage() {
            StreamStorage::Regular => {
                if protected.contains(&sector.sector_id()) {
                    return Err(Error::InvalidData(
                        "CFB stream overlaps container structures".into(),
                    ));
                }
                sector.byte_offset()
            }
            StreamStorage::Mini => {
                let index = sector.byte_offset() / compound.sector_size;
                let root_sector = root.sectors().get(index).ok_or_else(|| {
                    Error::InvalidData("CFB mini-sector is outside root chain".into())
                })?;
                root_sector.byte_offset() + sector.byte_offset() % compound.sector_size
            }
        };
        let end = physical
            .checked_add(count)
            .filter(|end| *end <= compound.data.len())
            .ok_or_else(|| {
                Error::InvalidData("CFB patch physical range is out of bounds".into())
            })?;
        ranges.push(physical..end);
        remaining -= count as u64;
    }
    Ok(ranges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fixture() -> Vec<u8> {
        let mut cfb = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        cfb.create_storage("/Unknown").unwrap();
        for (path, data) in [
            ("/Mini", vec![b'a'; 160]),
            ("/Regular", vec![b'b'; 5001]),
            ("/Unknown/Other", vec![b'c'; 5001]),
        ] {
            cfb.create_stream(path).unwrap().write_all(&data).unwrap();
        }
        let mut bytes = cfb.into_inner().into_inner();
        bytes.extend(b"uninterpreted trailer");
        bytes
    }

    #[test]
    fn patches_mini_and_regular_boundaries_without_changing_other_file_bytes() {
        let bytes = fixture();
        let entries = inspect_cfb_directory(&bytes).unwrap();
        let sector_size = inspect_cfb_overview(&bytes).unwrap().sector_size();
        for (path, offset, expected) in [
            ("/Mini", 62, b"aaaaaa".as_slice()),
            ("/Regular", sector_size - 2, b"bbbbbb"),
        ] {
            let entry = entries.iter().find(|e| e.path() == Some(path)).unwrap();
            let result = patch_cfb_stream_by_id_with_limit(
                &bytes,
                entry.id(),
                offset,
                expected,
                b"CHANGE",
                bytes.len(),
            )
            .unwrap();
            assert_eq!(result.bytes().len(), bytes.len());
            assert_eq!(result.patched_ranges().len(), 2);
            for (index, (old, new)) in bytes.iter().zip(result.bytes()).enumerate() {
                if !result.patched_ranges().iter().any(|r| r.contains(&index)) {
                    assert_eq!(old, new, "offset {index}");
                }
            }
            let mut wanted = read_cfb_stream(&bytes, path).unwrap();
            wanted[offset..offset + 6].copy_from_slice(b"CHANGE");
            assert_eq!(read_cfb_stream(result.bytes(), path).unwrap(), wanted);
            assert_eq!(inspect_cfb_directory(result.bytes()).unwrap(), entries);
            assert_eq!(
                read_cfb_stream(result.bytes(), "/Unknown/Other").unwrap(),
                vec![b'c'; 5001]
            );
            assert_eq!(
                &read_cfb_stream(&bytes, path).unwrap()[offset..offset + 6],
                expected
            );
            assert!(
                patch_cfb_stream_by_id_with_limit(
                    result.bytes(),
                    entry.id(),
                    offset,
                    expected,
                    b"CHANGE",
                    bytes.len()
                )
                .is_err()
            );
        }
    }

    #[test]
    fn rejects_unsupported_stale_out_of_bounds_and_over_budget_patches() {
        let bytes = fixture();
        let id = inspect_cfb_directory(&bytes)
            .unwrap()
            .iter()
            .find(|e| e.path() == Some("/Mini"))
            .unwrap()
            .id();
        for (entry, offset, expected, replacement) in [
            (0, 0, b"a".as_slice(), b"X".as_slice()),
            (usize::MAX, 0, b"a", b"X"),
            (id, usize::MAX, b"a", b"X"),
            (id, 160, b"a", b"X"),
            (id, 0, b"wrong", b"XXXXX"),
            (id, 0, b"a", b"XX"),
            (id, 0, b"", b""),
        ] {
            assert!(
                patch_cfb_stream_by_id_with_limit(
                    &bytes,
                    entry,
                    offset,
                    expected,
                    replacement,
                    bytes.len()
                )
                .is_err()
            );
        }
        assert!(matches!(
            patch_cfb_stream_by_id_with_limit(&bytes, id, 0, b"a", b"X", bytes.len() - 1),
            Err(Error::ResourceLimit {
                resource: "CFB patch output bytes",
                ..
            })
        ));
    }

    #[test]
    fn rejects_shared_allocations_and_damaged_container_chains() {
        let original = fixture();
        let entries = inspect_cfb_directory(&original).unwrap();
        let target = entries
            .iter()
            .find(|e| e.path() == Some("/Regular"))
            .unwrap();
        let other = entries
            .iter()
            .find(|e| e.path() == Some("/Unknown/Other"))
            .unwrap();
        let size = inspect_cfb_overview(&original).unwrap().sector_size();
        let directory =
            sector_offset(&original, read_u32_le(&original, 48).unwrap(), size).unwrap();
        let mut shared = original.clone();
        let start = directory + other.id() * 128 + 116;
        shared[start..start + 4].copy_from_slice(&target.start_sector().to_le_bytes());
        assert!(
            patch_cfb_stream_by_id_with_limit(&shared, target.id(), 0, b"b", b"X", shared.len())
                .is_err()
        );
        let mut cyclic = original;
        let fat = sector_offset(&cyclic, read_u32_le(&cyclic, 76).unwrap(), size).unwrap()
            + target.start_sector() as usize * 4;
        cyclic[fat..fat + 4].copy_from_slice(&target.start_sector().to_le_bytes());
        assert!(
            patch_cfb_stream_by_id_with_limit(&cyclic, target.id(), 0, b"b", b"X", cyclic.len())
                .is_err()
        );
    }

    #[test]
    fn requires_strict_validation_even_when_the_standard_reader_repairs_metadata() {
        let mut bytes = fixture();
        let id = inspect_cfb_directory(&bytes)
            .unwrap()
            .iter()
            .find(|e| e.path() == Some("/Mini"))
            .unwrap()
            .id();
        let size = inspect_cfb_overview(&bytes).unwrap().sector_size();
        let fat_id = read_u32_le(&bytes, 76).unwrap();
        let fat_entry = sector_offset(&bytes, fat_id, size).unwrap() + fat_id as usize * 4;
        bytes[fat_entry..fat_entry + 4].copy_from_slice(&LenientCfb::END_OF_CHAIN.to_le_bytes());
        assert!(open_cfb(&bytes).is_ok());
        assert!(
            matches!(patch_cfb_stream_by_id_with_limit(&bytes, id, 0, b"a", b"X", bytes.len()), Err(Error::InvalidData(message)) if message.contains("strict validation"))
        );
    }
}
