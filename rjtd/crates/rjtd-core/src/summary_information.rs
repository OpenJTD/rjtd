//! Bounded reader for the single-section SummaryInformation profile.
//! Only the numeric page cache is read. Other properties can contain user
//! information and are not interpreted or copied into diagnostics.

pub const SUMMARY_INFORMATION_PATH: &str = "/\x05SummaryInformation";
const FORMAT_ID: [u8; 16] = [
    0xe0, 0x85, 0x9f, 0xf2, 0xf9, 0x4f, 0x68, 0x10, 0xab, 0x91, 0x08, 0x00, 0x2b, 0x27, 0xb3, 0xd9,
];

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        data.get(at..)?.first_chunk::<4>()?.to_owned(),
    ))
}

/// The saved logical count can include multiple panels on the same sheet.
/// It may be stale and cannot locate a break or prescribe an allocation.
pub fn logical_page_count_candidate(bytes: &[u8]) -> Option<u32> {
    if bytes.get(..4)? != [0xfe, 0xff, 0, 0]
        || word(bytes, 24)? != 1
        || bytes.get(28..44)? != FORMAT_ID
        || word(bytes, 44)? != 48
    {
        return None;
    }
    let section = bytes.get(48..)?;
    if word(section, 0)? as usize != section.len() {
        return None;
    }
    let count = word(section, 4)? as usize;
    // The observed writers use 11 or 13 entries, in increasing offset order.
    // Older strings can leave the next value aligned to only two bytes.
    if !matches!(count, 11 | 13) {
        return None;
    }
    let directory = section.get(8..8 + 8 * count)?;
    let mut result = None;
    let mut start = word(directory, 4)? as usize;
    if start != directory.len() + 8 {
        return None;
    }
    for (i, item) in directory.as_chunks::<8>().0.iter().enumerate() {
        let end = if i + 1 == count {
            section.len()
        } else {
            word(directory, 8 * i + 12)? as usize
        };
        let value = section.get(start..end)?;
        if value.len() < 4 || !end.is_multiple_of(2) {
            return None;
        }
        if word(item, 0)? == 14 {
            if result.is_some() || value.len() != 8 || word(value, 0)? != 3 {
                return None;
            }
            let pages = word(value, 4)?;
            if pages == 0 || pages > i32::MAX as u32 {
                return None;
            }
            result = Some(pages);
        }
        start = end;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(data: &mut [u8], at: usize, v: u32) {
        data[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn sample(count: usize, pad: usize) -> Vec<u8> {
        let mut bytes = vec![0; 48 + 8 + 16 * count + pad];
        bytes[..2].copy_from_slice(&[0xfe, 0xff]);
        put(&mut bytes, 24, 1);
        bytes[28..44].copy_from_slice(&FORMAT_ID);
        put(&mut bytes, 44, 48);
        let section = &mut bytes[48..];
        let size = section.len() as u32;
        put(section, 0, size);
        put(section, 4, count as u32);
        for i in 0..count {
            let start = 8 + count * 8 + i * 8 + if i == 0 { 0 } else { pad };
            put(section, 8 + 8 * i, if i == 1 { 14 } else { (i + 1) as u32 });
            put(section, 12 + 8 * i, start as u32);
            put(section, start, 3);
            put(section, start + 4, 17);
        }
        bytes
    }

    #[test]
    fn reads_only_a_unique_bounded_positive_page_cache() {
        for (count, pad) in [(11, 2), (13, 0)] {
            let good = sample(count, pad);
            assert_eq!(logical_page_count_candidate(&good), Some(17));
            for len in 0..good.len() {
                assert_eq!(logical_page_count_candidate(&good[..len]), None);
            }
            let value = 48 + 8 + count * 8 + 8 + pad;
            for (at, v) in [
                (0, 0),
                (24, 2),
                (28, 0),
                (44, 0),
                (48, 0),
                (52, u32::MAX),
                (56, 14),
                (60, 0),
                (64, 2),
                (68, u32::MAX),
                (76, 16),
                (value, 2),
                (value + 4, 0),
                (value + 4, u32::MAX),
            ] {
                let mut bad = good.clone();
                put(&mut bad, at, v);
                assert_eq!(logical_page_count_candidate(&bad), None, "{at}");
            }
        }
    }
}
