//! Transactional stream replacement. Only edit an owned copy, even on error.
use super::*;
use std::io::{Seek, SeekFrom, Write};
use std::ops::Range;

/// One complete, expected-value checked change in a physical directory slot.
#[derive(Debug, Clone, Copy)]
pub struct CfbStreamReplacement<'a> {
    pub directory_id: usize,
    pub expected: &'a [u8],
    pub replacement: &'a [u8],
}

// A limit on logical stream bytes alone cannot bound FAT and directory growth.
struct Output<'a> {
    cursor: Cursor<Vec<u8>>,
    limit: usize,
    exceeded: &'a std::cell::Cell<Option<usize>>,
}

impl Read for Output<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.cursor.read(buf)
    }
}
impl Seek for Output<'_> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.cursor.seek(pos)
    }
}
impl Write for Output<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let end = usize::try_from(self.cursor.position())
            .unwrap_or(usize::MAX)
            .saturating_add(buf.len());
        if end > self.limit {
            self.exceeded.set(Some(end));
            return Err(std::io::Error::other("CFB output byte limit"));
        }
        self.cursor.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn limit_error(limit: usize, actual: usize) -> Error {
    Error::ResourceLimit {
        resource: "CFB output bytes",
        limit,
        actual,
    }
}

fn write_copy(
    data: Vec<u8>,
    limit: usize,
    write: impl FnOnce(&mut cfb::CompoundFile<Output<'_>>) -> std::io::Result<()>,
) -> Result<Vec<u8>> {
    if data.len() > limit {
        return Err(limit_error(limit, data.len()));
    }
    let create = data.is_empty();
    let exceeded = std::cell::Cell::new(None);
    let output = Output {
        cursor: Cursor::new(data),
        limit,
        exceeded: &exceeded,
    };
    let result = (|| {
        let mut file = if create {
            cfb::CompoundFile::create_with_version(cfb::Version::V3, output)?
        } else {
            cfb::CompoundFile::open_strict(output)?
        };
        write(&mut file)?;
        file.flush()?;
        Ok(file.into_inner().cursor.into_inner())
    })();
    if let Some(actual) = exceeded.get() {
        return Err(limit_error(limit, actual));
    }
    result
}

// Only new documents and recognized, classless compact copies get this ID.
const JTD_CLASS: &str = "78597001-1d84-11cf-9713-0020afd806f4";

/// Create a JTD compound file with a named body and its native segment index.
/// This does not supply any of Ichitaro's optional settings or layout streams.
pub fn create_document_text_cfb_with_limit(text: &[u8], limit: usize) -> Result<Vec<u8>> {
    let index = segments::initial(text.len())?;
    let bytes = write_copy(Vec::new(), limit, |file| {
        file.set_storage_clsid("/", JTD_CLASS.parse().expect("valid JTD class ID"))?;
        for (name, payload) in [("/DocumentText", text), (segments::PATH, index.as_slice())] {
            let mut stream = file.create_stream(name)?;
            stream.write_all(payload)?;
            stream.flush()?;
        }
        Ok(())
    })?;
    let mut check = cfb::CompoundFile::open_strict(Cursor::new(&bytes))?;
    let mut stream = check.open_stream("/DocumentText")?;
    let mut result = Vec::new();
    stream.read_to_end(&mut result)?;
    drop(stream);
    if result != text {
        return Err(Error::InvalidData("created CFB stream differs".into()));
    }
    Ok(bytes)
}

fn stream_bytes<'a>(data: &'a [u8], ranges: &'a [Range<usize>]) -> impl Iterator<Item = u8> + 'a {
    ranges.iter().flat_map(|r| data[r.clone()].iter().copied())
}

/// Rewrite existing streams, allowing their allocations and sizes to change.
/// Reopens the output strictly, checks directory identities and compares every
/// logical stream. The limit applies to the complete file, including metadata.
/// Free sectors and padding are not a byte-preservation or secure erasure API.
pub fn rewrite_cfb_streams_with_limit(
    data: &[u8],
    changes: &[CfbStreamReplacement<'_>],
    limit: usize,
) -> Result<Vec<u8>> {
    rewrite_cfb_with_additions(data, changes, &[], limit)
}

/// Apply a body rewrite and introduce exactly one previously absent /Font.
/// A new directory node can rotate the sibling tree. Every original entry
/// must keep its physical ID, kind and path, and unrelated streams their bytes.
pub fn rewrite_cfb_with_new_font_stream(
    data: &[u8],
    changes: &[CfbStreamReplacement<'_>],
    font: &[u8],
    limit: usize,
) -> Result<Vec<u8>> {
    rewrite_cfb_with_additions(
        data,
        changes,
        &[(crate::font_stream::FONT_STREAM_PATH, font)],
        limit,
    )
}

/// Add named streams in the same transaction as the replacements. New
/// parents are permitted for embedded objects. Only absolute ASCII paths
/// with ordinary CFB components are accepted, and no entry can be replaced
/// implicitly by an addition. Recheck every reachable identity and payload.
pub fn rewrite_cfb_with_additions(
    data: &[u8],
    changes: &[CfbStreamReplacement<'_>],
    additions: &[(&str, &[u8])],
    limit: usize,
) -> Result<Vec<u8>> {
    rewrite_checked(data, changes, additions, limit, false)
}

pub(super) fn add_legacy_index(data: &[u8], index: &[u8], limit: usize) -> Result<Vec<u8>> {
    rewrite_checked(data, &[], &[(segments::PATH, index)], limit, true)
}

fn rewrite_checked(
    data: &[u8],
    changes: &[CfbStreamReplacement<'_>],
    additions: &[(&str, &[u8])],
    limit: usize,
    add_legacy_index: bool,
) -> Result<Vec<u8>> {
    if data.len() > limit {
        return Err(limit_error(limit, data.len()));
    }
    if changes.is_empty() && additions.is_empty() {
        return Ok(data.to_vec());
    }
    cfb::CompoundFile::open_strict(Cursor::new(data))
        .map_err(|e| Error::InvalidData(format!("CFB rewrite strict validation failed: {e}")))?;
    let input = LenientCfb::open(data)?;
    let before = patch::validate_stream_ranges(&input)?;
    let mut new = std::collections::BTreeMap::new();
    let mut parents = std::collections::BTreeSet::new();
    let mut names = std::collections::BTreeSet::new();
    let mut size = 0usize;
    for &(path, body) in additions {
        size = size.saturating_add(body.len());
        if size > limit {
            return Err(limit_error(limit, size));
        }
        if !path.starts_with('/')
            || path.len() > 128
            || !path.is_ascii()
            || !(add_legacy_index && path == segments::PATH)
                && path[1..].split('/').any(|part| {
                    part.is_empty()
                        || part.len() > 31
                        || matches!(part, "." | "..")
                        || part
                            .bytes()
                            .any(|b| b < 32 || matches!(b, b'\\' | b':' | b'!'))
                })
            || !names.insert(path.to_ascii_uppercase())
        {
            return Err(Error::Unsupported("invalid or conflicting CFB addition"));
        }
        if input.entries.iter().any(|e| {
            e.path
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case(path))
        }) {
            return Err(Error::Unsupported("CFB stream already exists"));
        }
        for (index, _) in path.match_indices('/').skip(1) {
            let name = &path[..index];
            if let Some(e) = input.entries.iter().find(|e| {
                e.path
                    .as_deref()
                    .is_some_and(|p| p.eq_ignore_ascii_case(name))
            }) {
                if e.object_type != CfbObjectType::Storage || e.path.as_deref() != Some(name) {
                    return Err(Error::Unsupported("conflicting CFB storage path"));
                }
            } else {
                parents.insert(name);
            }
        }
        new.insert(path, body);
    }
    if parents
        .iter()
        .any(|p| names.contains(&p.to_ascii_uppercase()))
    {
        return Err(Error::Unsupported("nested CFB stream path"));
    }
    let mut edits = std::collections::HashMap::new();
    for change in changes {
        let id = change.directory_id;
        let ranges = before
            .get(&id)
            .ok_or_else(|| Error::NotFound(format!("CFB stream {id}")))?;
        if edits.insert(id, change.replacement).is_some()
            || !stream_bytes(data, ranges).eq(change.expected.iter().copied())
        {
            return Err(Error::InvalidData(
                "duplicate or stale CFB stream change".into(),
            ));
        }
        if change.replacement.len() > limit {
            return Err(limit_error(limit, change.replacement.len()));
        }
        if input.entries[id].path.is_none() {
            return Err(Error::Unsupported("CFB rewrite without a reachable stream"));
        }
    }
    // Avoid allocation or directory changes for same-sized edits.
    if additions.is_empty()
        && changes
            .iter()
            .all(|c| c.expected.len() == c.replacement.len())
    {
        let mut bytes = data.to_vec();
        for (id, replacement) in edits {
            let mut offset = 0;
            for range in &before[&id] {
                bytes[range.clone()].copy_from_slice(&replacement[offset..offset + range.len()]);
                offset += range.len();
            }
        }
        return Ok(bytes);
    }
    if !data.len().is_multiple_of(input.sector_size) {
        return Err(Error::Unsupported(
            "resizing a CFB with a partial trailing sector",
        ));
    }
    // A shorter stream may leave its old suffix in freed sectors. Clear
    // only the previous logical payloads in the private copy before reallocating.
    let mut scratch = data.to_vec();
    for id in edits.keys() {
        for range in &before[id] {
            scratch[range.clone()].fill(0);
        }
    }
    let mut bytes = write_copy(scratch, limit, |file| {
        if add_legacy_index {
            file.set_storage_clsid("/", JTD_CLASS.parse().expect("valid JTD class ID"))?;
        }
        for change in changes {
            let path = input.entries[change.directory_id]
                .path
                .as_deref()
                .ok_or_else(|| std::io::Error::other("missing CFB stream path"))?;
            let mut stream = file.open_stream(path)?;
            stream.set_len(change.replacement.len() as u64)?;
            stream.write_all(change.replacement)?;
            stream.flush()?;
        }
        for &path in &parents {
            file.create_storage(path)?;
        }
        for (&path, &body) in &new {
            let mut stream = file.create_new_stream(path)?;
            stream.write_all(body)?;
            stream.flush()?;
        }
        Ok(())
    })?;
    release_unused_root_sectors(&mut bytes)?;
    let output = LenientCfb::open(&bytes)?;
    let after = patch::validate_stream_ranges(&output)?;
    if !additions.is_empty() {
        for (id, b) in output.entries.iter().enumerate() {
            if b.object_type == CfbObjectType::Unknown
                || input
                    .entries
                    .get(id)
                    .is_some_and(|a| a.object_type != CfbObjectType::Unknown)
            {
                continue;
            }
            let path = b
                .path
                .as_deref()
                .ok_or(Error::Unsupported("unreachable CFB addition"))?;
            if b.object_type == CfbObjectType::Storage && parents.remove(path) {
                // MS-CFB §2.6.1 permits zero FILETIMEs for unrecorded times.
                // Generate repeatable new storages, never alter an existing one.
                bytes[storage_times(&output, id)?].fill(0);
                continue;
            }
            if b.object_type != CfbObjectType::Stream
                || new.remove(path).is_none_or(|body| {
                    after
                        .get(&id)
                        .is_none_or(|ranges| !stream_bytes(&bytes, ranges).eq(body.iter().copied()))
                })
            {
                return Err(Error::InvalidData("unexpected new CFB entry".into()));
            }
        }
        if input.entries.len() > output.entries.len() || !new.is_empty() || !parents.is_empty() {
            return Err(Error::InvalidData("missing added CFB entries".into()));
        }
    } else if input.entries.len() != output.entries.len() {
        return Err(Error::InvalidData("CFB directory size changed".into()));
    }
    for (id, (a, b)) in input.entries.iter().zip(&output.entries).enumerate() {
        if !additions.is_empty() && a.object_type == CfbObjectType::Unknown {
            continue;
        }
        if a.object_type != b.object_type
            || a.name != b.name
            || a.path != b.path
            || (additions.is_empty()
                && (a.left_id, a.right_id, a.child_id) != (b.left_id, b.right_id, b.child_id))
        {
            return Err(Error::InvalidData("CFB directory identity changed".into()));
        }
        if let Some(ranges) = before.get(&id) {
            let actual = stream_bytes(&bytes, &after[&id]);
            let matches = match edits.get(&id) {
                Some(wanted) => actual.eq(wanted.iter().copied()),
                None => actual.eq(stream_bytes(data, ranges)),
            };
            if !matches {
                return Err(Error::InvalidData(format!(
                    "CFB rewrite changed stream {id} unexpectedly"
                )));
            }
        }
    }
    cfb::CompoundFile::open_strict(Cursor::new(&bytes))
        .map_err(|e| Error::InvalidData(format!("CFB output strict validation failed: {e}")))?;
    Ok(bytes)
}

fn storage_times(file: &LenientCfb, id: usize) -> Result<Range<usize>> {
    let size = file.sector_size;
    let per_sector = size / 128;
    let sector = file
        .overview
        .directory_chain()
        .sectors()
        .get(id / per_sector);
    let offset = sector
        .and_then(|&n| sector_offset(&file.data, n, size))
        .ok_or_else(|| Error::InvalidData("CFB storage outside directory".into()))?;
    let start = offset + id % per_sector * 128 + 100;
    Ok(start..start + 16)
}

// Moving a mini stream into the regular FAT can shorten the logical root
// mini stream while leaving its old regular sectors linked. Only fix that
// writer-produced surplus. Incoming containers still require exact chains.
fn release_unused_root_sectors(bytes: &mut [u8]) -> Result<()> {
    let file = LenientCfb::open(bytes)?;
    let size = file.sector_size;
    let root = file.overview.root_start_sector();
    if root == LenientCfb::END_OF_CHAIN {
        return Ok(());
    }
    let chain = collect_sector_ids(&file.fat, root, None);
    let keep = file.overview.root_size().div_ceil(size as u64) as usize;
    if chain.status() != StreamChainStatus::Complete || chain.sectors().len() <= keep {
        return Ok(());
    }
    let invalid = || Error::InvalidData("CFB root chain outside file".into());
    if keep == 0 {
        let sector = *file
            .overview
            .directory_chain()
            .sectors()
            .first()
            .ok_or_else(invalid)?;
        let start = sector_offset(bytes, sector, size).ok_or_else(invalid)? + 116;
        bytes[start..start + 4].copy_from_slice(&LenientCfb::END_OF_CHAIN.to_le_bytes());
    }
    for (i, &id) in chain
        .sectors()
        .iter()
        .enumerate()
        .skip(keep.saturating_sub(1))
    {
        let slot = id as usize;
        let fat = *file
            .overview
            .fat_sector_ids()
            .get(slot / (size / 4))
            .ok_or_else(invalid)?;
        let start = sector_offset(bytes, fat, size).ok_or_else(invalid)? + slot % (size / 4) * 4;
        let value = if i < keep {
            LenientCfb::END_OF_CHAIN
        } else {
            LenientCfb::FREE_SECT
        };
        bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_new_jtd_files_without_reclassifying_existing_containers() {
        let id = |data: &[u8]| {
            cfb::CompoundFile::open_strict(Cursor::new(data))
                .unwrap()
                .root_entry()
                .clsid()
                .to_string()
        };
        let created = create_document_text_cfb_with_limit(b"text", 8192).unwrap();
        assert_eq!(id(&created), "78597001-1d84-11cf-9713-0020afd806f4");
        for data in [created, fixture()] {
            let extended =
                rewrite_cfb_with_additions(&data, &[], &[("/Font", b"test")], 65536).unwrap();
            assert_eq!(id(&extended), id(&data));
        }
    }

    fn fixture() -> Vec<u8> {
        let mut file =
            cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new()))
                .unwrap();
        file.create_storage("/Other").unwrap();
        for (name, data) in [
            ("/DocumentText", vec![5; 190]),
            ("/Other/A", vec![7; 6201]),
            ("/Other/B", vec![9; 101]),
        ] {
            file.create_stream(name).unwrap().write_all(&data).unwrap();
        }
        file.into_inner().into_inner()
    }

    #[test]
    fn only_new_embedding_parents_get_unrecorded_timestamps() {
        let mut data = fixture();
        let times = |data: &[u8], path: &str| {
            let f = LenientCfb::open(data).unwrap();
            let id = f
                .entries
                .iter()
                .position(|e| e.path.as_deref() == Some(path))
                .unwrap();
            storage_times(&f, id).unwrap()
        };
        let old = times(&data, "/Other");
        data[old].fill(17);
        let make = || {
            rewrite_cfb_with_additions(
                &data,
                &[],
                &[
                    ("/EmbedItems/0001/Content", b"picture"),
                    ("/Other/Added", b"kept"),
                ],
                65536,
            )
            .unwrap()
        };
        let edited = make();
        assert_eq!(edited, make());
        assert_eq!(&edited[times(&edited, "/Other")], &[17; 16]);
        for path in ["/EmbedItems", "/EmbedItems/0001"] {
            assert_eq!(&edited[times(&edited, path)], &[0; 16]);
        }
    }

    #[test]
    fn inserts_only_the_missing_font_and_rejects_a_second_insert() {
        let source = fixture();
        let names = ["Alpha", "Beta"];
        let (font, _) =
            crate::font_stream::register_font_names(None, &names, &Default::default(), 4096)
                .unwrap();
        let edited = rewrite_cfb_with_new_font_stream(&source, &[], &font, 65536).unwrap();
        assert_eq!(read_cfb_stream(&edited, "/Font").unwrap(), font);
        for path in ["/DocumentText", "/Other/A", "/Other/B"] {
            assert_eq!(
                read_cfb_stream(&source, path).unwrap(),
                read_cfb_stream(&edited, path).unwrap()
            );
        }
        assert!(rewrite_cfb_with_new_font_stream(&edited, &[], &font, 65536).is_err());
        assert!(rewrite_cfb_with_new_font_stream(&source, &[], &font, 16).is_err());
    }

    #[test]
    fn resizes_across_mini_cutoff_in_both_directions_and_checks_every_stream() {
        let mut data = fixture();
        let id = inspect_cfb_directory(&data)
            .unwrap()
            .into_iter()
            .find(|e| e.name() == "DocumentText")
            .unwrap()
            .id();
        let mut current = vec![5; 190];
        for n in [188, 260, 4095, 4096, 9000, 224, 62, 0, 1, 8100, 4095] {
            let text = vec![n as u8; n];
            let change = CfbStreamReplacement {
                directory_id: id,
                expected: &current,
                replacement: &text,
            };
            let new = rewrite_cfb_streams_with_limit(&data, &[change], 65536).unwrap();
            assert_eq!(read_cfb_stream(&new, "/DocumentText").unwrap(), text);
            assert_eq!(read_cfb_stream(&new, "/Other/A").unwrap(), vec![7; 6201]);
            assert_eq!(read_cfb_stream(&new, "/Other/B").unwrap(), vec![9; 101]);
            assert_eq!(read_cfb_stream(&data, "/DocumentText").unwrap(), current);
            current = text;
            data = new;
        }
    }

    #[test]
    fn refuses_stale_duplicate_partial_and_over_budget_changes() {
        let mut data = fixture();
        let id = inspect_cfb_directory(&data)
            .unwrap()
            .into_iter()
            .find(|e| e.name() == "DocumentText")
            .unwrap()
            .id();
        let change = CfbStreamReplacement {
            directory_id: id,
            expected: &[5; 190],
            replacement: &[3; 12000],
        };
        assert!(matches!(
            rewrite_cfb_streams_with_limit(&data, &[change], data.len()),
            Err(Error::ResourceLimit { .. })
        ));
        assert!(rewrite_cfb_streams_with_limit(&data, &[change, change], 65536).is_err());
        assert!(
            rewrite_cfb_streams_with_limit(
                &data,
                &[CfbStreamReplacement {
                    expected: &[],
                    ..change
                }],
                65536
            )
            .is_err()
        );
        data.push(123);
        assert!(rewrite_cfb_streams_with_limit(&data, &[change], 65536).is_err());
        assert!(matches!(
            create_document_text_cfb_with_limit(&[1; 1000], 512),
            Err(Error::ResourceLimit { .. })
        ));
    }
}
