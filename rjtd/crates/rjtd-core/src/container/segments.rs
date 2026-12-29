//! Native JTD directory of top-level streams. It is separate from the CFB
//! directory: the viewer needs both. Keep generic CFB rewrites independent.
use super::*;

pub(super) const PATH: &str = "/\u{4}JSRV_SegmentInformation";
const HEADER: usize = 240;
const RECORD: usize = 96;
const SIZE: usize = 68;
const KIND: usize = 72;

// Fixed prefix seen in the 65 controlled modern JTD files, apart from the
// record count. Keep the remaining header fields opaque.
fn header(count: u16) -> [u8; HEADER] {
    let mut bytes = [0; HEADER];
    bytes[..8].copy_from_slice(b"VDA_DOC\0");
    bytes[8..16].copy_from_slice(&[0, 1, 1, 16, 240, 24, 240, 0]);
    bytes[16..18].copy_from_slice(&(RECORD as u16).to_le_bytes());
    bytes[18..20].copy_from_slice(&count.to_le_bytes());
    bytes[20..36].copy_from_slice(&[0, 0, 1, 0, 0, 8, 1, 0, 0, 16, 1, 0, 0, 36, 1, 0]);
    bytes[144] = RECORD as u8;
    bytes
}

// Order and flags of the supported root entries. Nested picture streams
// contribute only their parent storage, whose size and flag are both zero.
const SLOTS: &[(&str, u8)] = &[
    ("DocumentViewStyles", 2),
    ("DocumentText", 2),
    ("Frame", 1),
    ("Header", 1),
    ("Font", 1),
    ("LineMark", 1),
    ("PaperMark", 1),
    ("PageMark", 1),
    ("EmbedItems", 0),
    ("Footnote", 2),
    ("FootnoteLink", 2),
];

#[derive(Default)]
struct Index([Option<u32>; SLOTS.len()]);

impl Index {
    fn set(&mut self, name: &str, storage: bool, size: u64) -> Option<()> {
        let i = SLOTS
            .iter()
            .position(|&(key, flag)| key == name && (flag == 0) == storage)?;
        self.0[i] = Some(u32::try_from(size).ok()?);
        Some(())
    }

    fn bytes(&self) -> Vec<u8> {
        let mut bytes = header(self.0.iter().flatten().count() as u16).to_vec();
        for (&(name, kind), &size) in SLOTS.iter().zip(&self.0) {
            let Some(size) = size else { continue };
            let mut record = [0; RECORD];
            for (unit, dst) in name.encode_utf16().zip(record[..64].as_chunks_mut::<2>().0) {
                *dst = unit.to_le_bytes();
            }
            record[SIZE..KIND].copy_from_slice(&size.to_le_bytes());
            record[KIND] = kind;
            bytes.extend(record);
        }
        bytes
    }
}

pub(super) fn initial(len: usize) -> Result<Vec<u8>> {
    let mut index = Index::default();
    index
        .set("DocumentText", false, len as u64)
        .ok_or(Error::Unsupported("oversize JTD body"))?;
    Ok(index.bytes())
}

/// Supply the two missing container identifiers on an edited copy of the
/// first compact writer's output. The model must also match its exact view.
/// Leave other classes, indexed files and unfamiliar directories alone.
pub fn index_legacy_compact_jtd(data: &[u8], limit: usize) -> Result<Option<Vec<u8>>> {
    if data.len() > limit {
        return Err(Error::ResourceLimit {
            resource: "CFB output bytes",
            limit,
            actual: data.len(),
        });
    }
    let file = cfb::CompoundFile::open_strict(Cursor::new(data))?;
    if !file.root_entry().clsid().is_nil() {
        return Ok(None);
    }
    let mut index = Index::default();
    for entry in file.read_root_storage() {
        if index
            .set(entry.name(), entry.is_storage(), entry.len())
            .is_none()
        {
            return Ok(None);
        }
    }
    for name in [
        "DocumentText",
        "DocumentViewStyles",
        "LineMark",
        "PaperMark",
        "PageMark",
    ] {
        if !file.is_stream(name) {
            return Ok(None);
        }
    }
    rewrite::add_legacy_index(data, &index.bytes(), limit).map(Some)
}

/// Keep the writer's own segment index in sync with stream growth and
/// additions. Only update a byte-exact match. Other producers' directories,
/// including records we cannot interpret, retain their original bytes.
pub fn rewrite_jtd_with_additions(
    data: &[u8],
    changes: &[CfbStreamReplacement<'_>],
    additions: &[(&str, &[u8])],
    limit: usize,
) -> Result<Vec<u8>> {
    let preserve = || rewrite_cfb_with_additions(data, changes, additions, limit);
    if data.len() > limit
        || (additions.is_empty()
            && changes
                .iter()
                .all(|c| c.expected.len() == c.replacement.len()))
    {
        return preserve();
    }
    let entries = inspect_cfb_directory(data)?;
    let Some(dir) = entries.iter().find(|e| e.path() == Some(PATH)) else {
        return preserve();
    };
    let mut index = Index::default();
    for e in &entries {
        let Some(name) = e.path().and_then(|p| p.strip_prefix('/')) else {
            continue;
        };
        if name.is_empty() || name.contains('/') || e.id() == dir.id() {
            continue;
        }
        if index
            .set(name, e.kind() == CfbDirectoryEntryKind::Storage, e.size())
            .is_none()
        {
            return preserve();
        }
    }
    let expected = index.bytes();
    if dir.size() != expected.len() as u64 {
        return preserve();
    }
    let old = read_cfb_stream_by_id_with_limit(data, dir.id(), expected.len())?;
    if !old.is_complete() || old.bytes() != expected {
        return preserve();
    }
    let bad = || Error::Unsupported("unrecognized JTD segment");
    for c in changes {
        let entry = entries.get(c.directory_id).ok_or_else(bad)?;
        if entry.path().and_then(|p| p.strip_prefix('/')) == Some(entry.name()) {
            index
                .set(entry.name(), false, c.replacement.len() as u64)
                .ok_or_else(bad)?;
        }
    }
    for &(path, payload) in additions {
        let name = path.strip_prefix('/').ok_or_else(bad)?;
        if let Some((root, _)) = name.split_once('/') {
            index.set(root, true, 0).ok_or_else(bad)?;
        } else {
            index
                .set(name, false, payload.len() as u64)
                .ok_or_else(bad)?;
        }
    }
    let next = index.bytes();
    if next == expected {
        return preserve();
    }
    let mut all = changes.to_vec();
    all.push(CfbStreamReplacement {
        directory_id: dir.id(),
        expected: &expected,
        replacement: &next,
    });
    rewrite_cfb_with_additions(data, &all, additions, limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    const LIMIT: usize = 65536;
    fn assert_index(data: &[u8], expected: &[(&str, u8)]) {
        let bytes = read_cfb_stream(data, PATH).unwrap();
        assert_eq!(&bytes[..8], b"VDA_DOC\0");
        assert_eq!(&bytes[14..18], &[240, 0, 96, 0]);
        assert_eq!(
            usize::from(u16::from_le_bytes(bytes[18..20].try_into().unwrap())),
            expected.len()
        );
        assert_eq!(bytes.len(), 240 + 96 * expected.len());
        for (r, &(name, kind)) in bytes[240..].as_chunks::<96>().0.iter().zip(expected) {
            let units = r[..64]
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .take_while(|u| *u != 0)
                .collect::<Vec<_>>();
            assert_eq!(String::from_utf16(&units).unwrap(), name);
            let len = if kind == 0 {
                0
            } else {
                read_cfb_stream(data, &format!("/{name}")).unwrap().len()
            };
            assert_eq!(&r[68..72], &(len as u32).to_le_bytes());
            assert_eq!(&r[72..76], &[kind, 0, 0, 0]);
        }
    }
    #[test]
    fn indexes_resized_streams_and_embedded_storage_once() {
        let data = create_document_text_cfb_with_limit(b"first", LIMIT).unwrap();
        assert_index(&data, &[("DocumentText", 2)]);
        let body = inspect_cfb_directory(&data)
            .unwrap()
            .into_iter()
            .find(|e| e.name() == "DocumentText")
            .unwrap();
        let changes = [CfbStreamReplacement {
            directory_id: body.id(),
            expected: b"first",
            replacement: &[7; 5500],
        }];
        let additions: [(&str, &[u8]); 4] = [
            ("/Font", b"family"),
            ("/EmbedItems/EmbeddingInfo", b"data"),
            ("/EmbedItems/Embedding 1/Contents", b"pic"),
            ("/DocumentViewStyles", b"view"),
        ];
        let out = rewrite_jtd_with_additions(&data, &changes, &additions, LIMIT).unwrap();
        assert_index(
            &out,
            &[
                ("DocumentViewStyles", 2),
                ("DocumentText", 2),
                ("Font", 1),
                ("EmbedItems", 0),
            ],
        );
        assert!(rewrite_jtd_with_additions(&data, &changes, &additions, out.len() - 1).is_err());
        assert!(rewrite_jtd_with_additions(&out, &changes, &[], LIMIT).is_err());
    }
    #[test]
    fn legacy_index_requires_an_unclassified_file_with_only_known_roots() {
        use std::io::Write;
        let make = |class: Option<&str>, extra: Option<&str>| {
            let mut f = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
            if let Some(id) = class {
                f.set_storage_clsid("/", id.parse().unwrap()).unwrap();
            }
            for name in [
                "DocumentText",
                "DocumentViewStyles",
                "LineMark",
                "PageMark",
                "PaperMark",
            ]
            .into_iter()
            .chain(extra)
            {
                f.create_stream(name).unwrap().write_all(b"v").unwrap();
            }
            f.into_inner().into_inner()
        };
        for data in [
            make(Some("12345678-1234-1234-1234-123456789abc"), None),
            make(None, Some("Foreign")),
            make(None, Some(PATH)),
        ] {
            assert!(index_legacy_compact_jtd(&data, LIMIT).unwrap().is_none());
        }
        let data = make(None, None);
        assert!(rewrite_cfb_with_additions(&data, &[], &[(PATH, b"v")], LIMIT).is_err());
        assert!(index_legacy_compact_jtd(&data, data.len() - 1).is_err());
        let copy = index_legacy_compact_jtd(&data, LIMIT).unwrap().unwrap();
        let file = cfb::CompoundFile::open_strict(Cursor::new(&copy)).unwrap();
        assert_eq!(
            file.root_entry().clsid().to_string(),
            "78597001-1d84-11cf-9713-0020afd806f4"
        );
        assert!(index_legacy_compact_jtd(&copy, LIMIT).unwrap().is_none());
    }

    #[test]
    fn leaves_unrecognized_index_bytes_alone() {
        let data = create_document_text_cfb_with_limit(b"body", LIMIT).unwrap();
        let dir = inspect_cfb_directory(&data)
            .unwrap()
            .into_iter()
            .find(|e| e.path() == Some(PATH))
            .unwrap();
        let old = read_cfb_stream(&data, PATH).unwrap();
        let mut other = old.clone();
        other[100] = 7;
        let change = CfbStreamReplacement {
            directory_id: dir.id(),
            expected: &old,
            replacement: &other,
        };
        let original = rewrite_cfb_streams_with_limit(&data, &[change], LIMIT).unwrap();
        let result =
            rewrite_jtd_with_additions(&original, &[], &[("/Font", b"face")], LIMIT).unwrap();
        assert_eq!(read_cfb_stream(&result, PATH).unwrap(), other);
    }
}
