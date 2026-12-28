//! Bounded view of the observed big-endian delta profile of /LineMark.
//! Other profiles and trailing data remain available in the original stream.

pub const HEADER_BYTES: usize = 18;
pub const COUNT_OFFSET: usize = 8;
pub const RECORD_BYTES: usize = 4;
pub const BASE_UNIT: usize = 16;

/// Observed 0915 terminal delta, modulo 2^16. The caller must establish
/// which units the profile counts and verify the record and payload bounds.
/// The sign alone cannot distinguish this value from a body row.
pub fn terminal_reset(units: usize) -> i16 {
    (units as i16).wrapping_neg().wrapping_sub(2)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineMarkInterval {
    pub record_index: usize,
    pub unit_start: usize,
    pub unit_end: usize,
    pub flag_word: u16,
}

impl LineMarkInterval {
    pub fn delta(&self) -> usize {
        self.unit_end - self.unit_start
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LineMarkDeltas<'a> {
    records: &'a [u8],
    declared: Option<u16>,
}

impl<'a> LineMarkDeltas<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self::from_header(bytes, HEADER_BYTES, COUNT_OFFSET)
    }

    /// Older 0902 streams omit a four-byte field before the counts. Require
    /// the observed 16-bit counts in all three big-endian words. Opt in at
    /// the layout boundary, since a version alone does not identify a page.
    pub fn short_header_0902(bytes: &'a [u8]) -> Option<Self> {
        let [9, 2, 0, 0, _, _, 0, 0, _, _, 0, 0, _, _] = bytes.get(..14)? else {
            return None;
        };
        Some(Self::from_header(bytes, 14, 4))
    }

    fn from_header(bytes: &'a [u8], header: usize, offset: usize) -> Self {
        let declared = bytes
            .get(offset..offset + 2)
            .map(|v| u16::from_be_bytes([v[0], v[1]]));
        Self {
            records: bytes.get(header..).unwrap_or_default(),
            declared,
        }
    }

    pub fn declared_count(self) -> Option<usize> {
        self.declared.map(usize::from)
    }

    pub fn capacity(self) -> usize {
        self.records.len() / RECORD_BYTES
    }

    /// Admission for model consumers requires a nonempty, physically present record array.
    /// This does not establish a mapping to page coordinates.
    pub fn complete_count(self) -> Option<usize> {
        self.declared_count()
            .filter(|&n| n != 0 && n <= self.capacity())
    }

    /// Raw access also exposes the first non-positive delta for diagnostics.
    pub fn record(self, index: usize) -> Option<(i16, u16)> {
        if index >= self.declared_count()? {
            return None;
        }
        let offset = index * RECORD_BYTES;
        let record = self.records.get(offset..offset + RECORD_BYTES)?;
        Some((
            i16::from_be_bytes([record[0], record[1]]),
            u16::from_be_bytes([record[2], record[3]]),
        ))
    }

    /// The diagnostic prefix is bounded by both counts and ends at the first non-positive delta.
    pub fn intervals(self) -> impl Iterator<Item = LineMarkInterval> + 'a {
        let limit = self.declared_count().unwrap_or(0).min(self.capacity());
        let mut unit_start = BASE_UNIT;
        (0..limit)
            .map_while(move |record_index| {
                let (delta, flag_word) = self.record(record_index)?;
                if delta <= 0 {
                    return None;
                }
                let unit_end = unit_start.checked_add(delta as usize)?;
                let interval = LineMarkInterval {
                    record_index,
                    unit_start,
                    unit_end,
                    flag_word,
                };
                unit_start = unit_end;
                Some(interval)
            })
            .fuse()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_wraps_across_both_signed_and_unsigned_boundaries() {
        for (units, expected) in [
            (0, -2),
            (32766, i16::MIN),
            (32767, i16::MAX),
            (32768, 32766),
            (65533, 1),
            (65534, 0),
            (65535, -1),
            (65536, -2),
        ] {
            assert_eq!(terminal_reset(units), expected);
        }
    }

    #[test]
    fn short_header_requires_its_own_counts_and_limits() {
        let mut bytes = [
            9, 2, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0, 2, 0, 7, 0, 3, 0, 1, 0, 3, 255, 248, 0, 2,
        ];
        let view = LineMarkDeltas::short_header_0902(&bytes).unwrap();
        assert_eq!(view.complete_count(), Some(3));
        assert_eq!(view.record(0), Some((7, 3)));
        assert_eq!(view.record(2), Some((-8, 2)));
        assert_eq!(view.intervals().last().unwrap().unit_end, BASE_UNIT + 8);
        assert_eq!(LineMarkDeltas::new(&bytes).declared_count(), Some(1));
        for n in 0..bytes.len() {
            assert!(
                LineMarkDeltas::short_header_0902(&bytes[..n])
                    .and_then(LineMarkDeltas::complete_count)
                    .is_none()
            );
        }
        for i in [0, 1, 2, 3, 6, 7, 10, 11] {
            bytes[i] ^= 1;
            assert!(LineMarkDeltas::short_header_0902(&bytes).is_none());
            bytes[i] ^= 1;
        }
    }

    #[test]
    fn truncated_arrays_only_supply_a_diagnostic_prefix() {
        let mut bytes = [0u8; HEADER_BYTES + 6];
        bytes[COUNT_OFFSET + 1] = 2;
        bytes[HEADER_BYTES..].copy_from_slice(&[0, 5, 0x12, 0x34, 0, 6]);
        let view = LineMarkDeltas::new(&bytes);
        assert_eq!(view.complete_count(), None);
        assert_eq!(view.record(1), None);
        assert_eq!(view.record(usize::MAX), None);
        assert_eq!(
            view.intervals().collect::<Vec<_>>(),
            [LineMarkInterval {
                record_index: 0,
                unit_start: 16,
                unit_end: 21,
                flag_word: 0x1234,
            }]
        );
        for end in 0..HEADER_BYTES + RECORD_BYTES {
            assert_eq!(LineMarkDeltas::new(&bytes[..end]).intervals().count(), 0);
        }
    }

    #[test]
    fn diagnostic_walk_never_resumes_after_a_stop_or_declared_end() {
        let mut bytes = [0u8; HEADER_BYTES + 12];
        bytes[COUNT_OFFSET + 1] = 3;
        bytes[HEADER_BYTES..].copy_from_slice(&[0, 5, 0, 0, 0xff, 0xff, 0, 1, 0, 4, 0, 2]);
        let view = LineMarkDeltas::new(&bytes);
        assert_eq!(view.complete_count(), Some(3));
        assert_eq!(view.record(1), Some((-1, 1)));
        let mut iter = view.intervals();
        assert_eq!(iter.next().unwrap().delta(), 5);
        assert_eq!(iter.next(), None);
        assert_eq!(iter.next(), None);
        drop(iter);
        bytes[COUNT_OFFSET + 1] = 1;
        let view = LineMarkDeltas::new(&bytes);
        assert_eq!(view.record(1), None);
        assert_eq!(view.intervals().count(), 1);
    }
}
