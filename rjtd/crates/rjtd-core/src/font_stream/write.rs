//! Write only the observed regular FontV.01 record. The extra fields are
//! opaque profile bytes, not a claim about a font's metrics or a font file.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const REGULAR: [u8; 10] = [1, 0x90, 0, 0, 0, 0x80, 3, 2, 1, 0x32];
const TRAILER: [u8; 18] = [
    1, 0, 0, 4, 0, 0x82, 0, 1, 0, 0, 0, 0, 0x6a, 0x19, 0x6e, 0x96, 0, 0,
];

fn known_record(entry: &FontEntry) -> bool {
    let raw = entry.raw();
    let end = FONT_ENTRY_NAME_OFFSET + 2 * (entry.name().encode_utf16().count() + 1);
    raw.get(2..20) == Some(&[0; 18])
        && matches!(
            raw.get(20..30),
            Some(
                [1, 0x90, 0, 0, 0, 0x80, 3, 2, 1, 0x11 | 0x31 | 0x32]
                    | [1, 0x2c, 0, 0, 0, 0x80, 3, 2, 1, 0x32]
            )
        )
        && raw.get(end..) == Some(&TRAILER)
}

/// Append missing family names in first-use order, preserving original
/// entries verbatim. Reserve any referenced IDs without matching entries:
/// a new name must never change how older text resolves an unknown ID.
/// Returns the entire stream and the corresponding ID for every request.
pub fn register_font_names(
    original: Option<&[u8]>,
    names: &[&str],
    reserved: &BTreeSet<u16>,
    limit: usize,
) -> Result<(Vec<u8>, Vec<u16>)> {
    let original = original.unwrap_or(b"FontV.01\0\0");
    let check = |actual| {
        if actual > limit {
            Err(Error::ResourceLimit {
                resource: "JTD font stream bytes",
                limit,
                actual,
            })
        } else {
            Ok(())
        }
    };
    check(original.len())?;
    let before = parse_font_entries(original);
    let mut count =
        declared_font_count(original).ok_or(Error::Unsupported("unknown Font header"))?;
    if before.len() != usize::from(count)
        || (count == 0 && original.len() != FONT_STREAM_HEADER_LEN)
    {
        return Err(Error::Unsupported("incomplete Font table"));
    }
    let mut used = BTreeSet::new();
    let mut by_name = BTreeMap::new();
    for entry in &before {
        if entry.id() >= 0xfffd || !used.insert(entry.id()) {
            return Err(Error::Unsupported("invalid or duplicate Font ID"));
        }
        by_name
            .entry(entry.name().to_lowercase())
            .and_modify(|v| *v = None)
            .or_insert(Some(entry.id()));
    }
    let mut next = used.last().copied().unwrap_or(0) + 1;
    let mut bytes = original.to_vec();
    let mut ids = Vec::new();
    for &name in names {
        if name.len() > FONT_NAME_MAX_UNITS * 3
            || name.trim() != name
            || !looks_like_font_name(name)
        {
            return Err(Error::Unsupported("invalid JTD font family name"));
        }
        let key = name.to_lowercase();
        if let Some(id) = by_name.get(&key) {
            ids.push(id.ok_or(Error::Unsupported("ambiguous JTD font family"))?);
            continue;
        }
        if bytes.len() == original.len() && !before.iter().all(known_record) {
            return Err(Error::Unsupported("unknown Font record profile"));
        }
        while next < 0xfffd && reserved.contains(&next) {
            next += 1;
        }
        if next >= 0xfffd {
            return Err(Error::Unsupported("no available JTD font ID"));
        }
        let size = FONT_ENTRY_NAME_OFFSET + 2 * (name.encode_utf16().count() + 1) + TRAILER.len();
        check(bytes.len().saturating_add(size))?;
        bytes.extend(next.to_be_bytes());
        bytes.extend([0; 18]);
        bytes.extend(REGULAR);
        bytes.extend(name.encode_utf16().flat_map(u16::to_be_bytes));
        bytes.extend([0, 0]);
        bytes.extend(TRAILER);
        by_name.insert(key, Some(next));
        ids.push(next);
        next += 1;
        count = count
            .checked_add(1)
            .ok_or(Error::Unsupported("full Font table"))?;
    }
    bytes[8..10].copy_from_slice(&count.to_be_bytes());
    let after = parse_font_entries(&bytes);
    if after.len() != usize::from(count) || !after.starts_with(&before) {
        return Err(Error::InvalidData(
            "Font entries changed when reopened".into(),
        ));
    }
    let reopened: BTreeMap<_, _> = after
        .iter()
        .map(|entry| (entry.id(), entry.name()))
        .collect();
    if names.iter().zip(&ids).any(|(name, id)| {
        reopened
            .get(id)
            .is_none_or(|actual| actual.to_lowercase() != name.to_lowercase())
    }) {
        return Err(Error::InvalidData("Font name did not round trip".into()));
    }
    Ok((bytes, ids))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_records_and_rejects_unsafe_extensions() {
        let reserve = BTreeSet::from([1, 3]);
        let (a, ids) = register_font_names(
            None,
            &["江戸", "Lucida Grande", "lucida grande"],
            &reserve,
            1024,
        )
        .unwrap();
        assert_eq!(ids, [2, 4, 4]);
        let (b, ids) =
            register_font_names(Some(&a), &["江戸", "서울 명조"], &reserve, 1024).unwrap();
        assert_eq!(ids, [2, 5]);
        assert_eq!(a[10..], b[10..a.len()]);
        for name in ["", "A\0B", " Foo", "A\nB", "\u{202e}Font", &"大".repeat(81)] {
            assert!(register_font_names(Some(&a), &[name], &reserve, 1024).is_err());
        }
        for offset in [0, 9, 30, a.len() - 1] {
            let mut bad = a.clone();
            bad[offset] ^= 1;
            assert!(register_font_names(Some(&bad), &["New"], &reserve, 1024).is_err());
        }
        assert!(register_font_names(Some(&a), &["New"], &reserve, a.len()).is_err());
    }
}
