//! Bounded plain-text slots in the observed `/Header` Ssmg profile.
//! Slot roles and layout are interpreted separately; other profiles stay raw.

pub const HEADER_PATH: &str = "/Header";

/// Sequential and extended view records for the bounded plain-slot profile.
pub const SLOT_FORMAT: &[u8] = &[0, 0, 0x40, 0x80, 0, 0x30, 0x80, 0, 0x80, 0, 2, 0x80, 0, 0];
pub const SLOT_STYLE: &[u8] = &[0, 0, 0, 0, 0, 0, 0x40, 0, 0];
pub const RUNNING_FORMAT: &[u8] = &[
    0x20, 4, 0, 0x10, 0, 0, 0x44, 0xff, 0xfe, 0x80, 0, 0x30, 0x80, 0, 0x80, 0, 2, 0x80, 0, 0, 0xff,
    0xff, 0, 0,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderTextCandidate {
    slot_id: u32,
    text: String,
    byte_start: usize,
    byte_end: usize,
}

impl HeaderTextCandidate {
    pub fn slot_id(&self) -> u32 {
        self.slot_id
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn byte_start(&self) -> usize {
        self.byte_start
    }
    pub fn byte_end(&self) -> usize {
        self.byte_end
    }
}

pub fn parse_header_text_candidates(data: &[u8]) -> Option<Vec<HeaderTextCandidate>> {
    read_slots(data, false)
}

/// Two styled header slots sharing the older page-number directory. Keep
/// plain-slot callers separate so they cannot mistake these for facing pages.
pub fn panel_header_text_candidates(data: &[u8]) -> Option<[HeaderTextCandidate; 2]> {
    let [number, left, right]: [_; 3] = read_slots(data, true)?.try_into().ok()?;
    (number.slot_id == 0
        && number.text == "- ? -"
        && left.slot_id == 1
        && !left.text.trim().is_empty()
        && right.slot_id == 2
        && right.text == "　")
        .then_some([left, right])
}

fn read_slots(data: &[u8], panels: bool) -> Option<Vec<HeaderTextCandidate>> {
    let be32 = |offset| {
        Some(u32::from_be_bytes(
            data.get(offset..offset + 4)?.try_into().ok()?,
        ))
    };
    if data.get(..8) != Some(b"SsmgV.01") || be32(12)? != 0x100 {
        return None;
    }
    let count = usize::try_from(be32(8)?).ok()?;
    if !(1..=9).contains(&count) || data.len() != 16 + count * (512 + 24) + 8 {
        return None;
    }
    let table = 16 + count * 512;
    if be32(table)? != 0 || be32(data.len() - 4)? != 0 {
        return None;
    }
    let mut entries: Vec<HeaderTextCandidate> = Vec::with_capacity(count);
    for index in 0..count {
        let slot = 16 + index * 512;
        let units = usize::try_from(be32(slot + 12)?).ok()?;
        // A text slot occupies the first 256 bytes; its paired TCnt slot is empty.
        if units == 0 || units > 117 {
            return None;
        }
        let mut start = slot + 16;
        let end = start + units * 2;
        let record = table + 4 + index * 24;
        let declared = usize::try_from(be32(record + 8)?).ok()?;
        if declared > 256 {
            return None;
        }
        let limit = slot + 4 + declared;
        if be32(slot)? != if index == 0 { (count * 2) as u32 } else { 0 }
            || data.get(slot + 4..slot + 12) != Some(b"TextV.01")
            || data.get(end..end + 1) != Some(&[0])
            || data.get(limit..slot + 260)?.iter().any(|byte| *byte != 0)
            || data.get(slot + 260..slot + 268) != Some(b"TCntV.01")
            || data
                .get(slot + 268..slot + 512)?
                .iter()
                .any(|byte| *byte != 0)
        {
            return None;
        }
        if panels && index > 0 {
            // The 0010 prefix names paragraph style 5. Style runs cover the
            // prefix as well, whereas the exported text range must exclude it.
            let prefix = data.get(start..end)?.get(..26)?;
            if !prefix
                .as_chunks::<2>()
                .0
                .iter()
                .map(|w| u16::from_be_bytes(*w))
                .eq([28, 16, 13, 0, 0, 1, 5, 65535, 0, 13, 0, 16, 31])
            {
                return None;
            }
            use crate::document_text::{DocumentTextStyleEvent, parse_document_text_style_section};
            let styles = parse_document_text_style_section(data.get(slot - 16..limit)?);
            let mut covered = 0_u32;
            for event in styles.events() {
                let size = match event {
                    DocumentTextStyleEvent::Run(run) => run.length(),
                    DocumentTextStyleEvent::PropertyChange(change) => change.consumed_units(),
                };
                covered = covered.checked_add(size)?;
            }
            if styles.truncated()
                || !styles.diagnostics().is_empty()
                || !styles.trailing_bytes().is_empty()
                || !styles.terminal_bytes().is_empty()
                || covered as usize != units
            {
                return None;
            }
            start += 26;
        } else if limit != end + 5 || be32(end + 1)? != units as u32 {
            return None;
        }
        let id = be32(record)?;
        if entries.iter().any(|entry| entry.slot_id == id)
            || be32(record + 4)? != 0
            || be32(record + 12)? != 1
            || be32(record + 16)? != 1
            || be32(record + 20)? != (index * 2) as u32
        {
            return None;
        }
        let words = data[start..end]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|word| u16::from_be_bytes(*word))
            .collect::<Vec<_>>();
        let text = String::from_utf16(&words).ok()?;
        if text
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '\u{fffe}' | '\u{ffff}'))
        {
            return None;
        }
        entries.push(HeaderTextCandidate {
            slot_id: id,
            text,
            byte_start: start,
            byte_end: end,
        });
    }
    Some(entries)
}

/// Encode the checked plain-text slot profile. Preserve role order and
/// both the UTF-16 length and its matching style-run coverage.
pub fn create_header_text_slots(values: &[(u32, &str)]) -> Option<Vec<u8>> {
    let bytes = encode_slots(values)?;
    let actual = parse_header_text_candidates(&bytes)?;
    actual
        .iter()
        .map(|e| (e.slot_id(), e.text()))
        .eq(values.iter().copied())
        .then_some(bytes)
}

fn encode_slots(values: &[(u32, &str)]) -> Option<Vec<u8>> {
    if !(1..=9).contains(&values.len())
        || values
            .iter()
            .any(|(id, s)| *id > 8 || s.is_empty() || s.encode_utf16().take(118).count() > 117)
    {
        return None;
    }
    let mut bytes = vec![0; 16 + values.len() * 536 + 8];
    bytes[..8].copy_from_slice(b"SsmgV.01");
    bytes[8..12].copy_from_slice(&(values.len() as u32).to_be_bytes());
    bytes[12..16].copy_from_slice(&256_u32.to_be_bytes());
    bytes[16..20].copy_from_slice(&(values.len() as u32 * 2).to_be_bytes());
    let table = 16 + values.len() * 512;
    for (index, &(id, text)) in values.iter().enumerate() {
        let slot = 16 + index * 512;
        let words = text.encode_utf16().collect::<Vec<_>>();
        bytes[slot + 4..slot + 12].copy_from_slice(b"TextV.01");
        bytes[slot + 12..slot + 16].copy_from_slice(&(words.len() as u32).to_be_bytes());
        for (i, word) in words.iter().enumerate() {
            bytes[slot + 16 + i * 2..slot + 18 + i * 2].copy_from_slice(&word.to_be_bytes());
        }
        let end = slot + 16 + words.len() * 2;
        bytes[end + 1..end + 5].copy_from_slice(&(words.len() as u32).to_be_bytes());
        bytes[slot + 260..slot + 268].copy_from_slice(b"TCntV.01");
        for (i, value) in [id, 0, 17 + words.len() as u32 * 2, 1, 1, index as u32 * 2]
            .into_iter()
            .enumerate()
        {
            let at = table + 4 + index * 24 + i * 4;
            bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        slots(&[(0_u32, "- ? -"), (1, "A日😀")])
    }

    fn slots(values: &[(u32, &str)]) -> Vec<u8> {
        encode_slots(values).unwrap()
    }

    #[test]
    fn recorded_headers_keep_style_prefixes_out_of_visible_ranges() {
        let prefix =
            String::from_utf16(&[28, 16, 13, 0, 0, 1, 5, 65535, 0, 13, 0, 16, 31]).unwrap();
        let left = format!("{prefix}A日😀");
        let right = format!("{prefix}　");
        let values = [(0, "- ? -"), (1, &left), (2, &right)];
        assert!(create_header_text_slots(&values).is_none());
        let header = slots(&values);
        assert!(parse_header_text_candidates(&header).is_none());
        let titles = panel_header_text_candidates(&header).unwrap();
        assert_eq!(titles[0].text(), "A日😀");
        assert_eq!((titles[0].byte_start(), titles[0].byte_end()), (570, 578));
        for offset in [557, 582, 1556 + 24 + 11, 1556 + 48 + 3] {
            let mut bad = header.clone();
            bad[offset] ^= 1;
            assert!(panel_header_text_candidates(&bad).is_none());
        }
    }

    #[test]
    fn reads_plain_slots_using_tail_ids_and_utf16_ranges() {
        let bytes = fixture();
        assert_eq!(
            create_header_text_slots(&[(0, "- ? -"), (1, "A日😀")]).unwrap(),
            bytes
        );
        let entries = parse_header_text_candidates(&bytes).unwrap();
        assert_eq!(entries[1].slot_id(), 1);
        assert_eq!(entries[1].text(), "A日😀");
        assert_eq!((entries[1].byte_start(), entries[1].byte_end()), (544, 552));
    }

    #[test]
    fn rejects_truncation_duplicate_ids_styled_slots_and_invalid_utf16() {
        let original = fixture();
        for cut in [0, 12, 16, 100, original.len() - 1] {
            assert!(parse_header_text_candidates(&original[..cut]).is_none());
        }
        for (offset, value) in [
            (8, 255),
            (16 + 2 * 512 + 4 + 24 + 3, 0),
            (16 + 268, 1),
            (544, 0xdc),
        ] {
            let mut bytes = original.clone();
            bytes[offset] = value;
            assert!(
                parse_header_text_candidates(&bytes).is_none(),
                "offset {offset}"
            );
        }
    }
}
