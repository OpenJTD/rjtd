//! Bounded LH5 writer for existing single-member JustCompressedDocument files.
//! Fixed canonical trees and one candidate per three-byte prefix keep matching
//! linear. No dictionary references precede the beginning of the input.
use super::*;

struct Bits {
    out: Vec<u8>,
    pending: u32,
    n: usize,
    limit: usize,
}
impl Bits {
    fn put(&mut self, value: usize, count: usize) -> Result<()> {
        debug_assert!(count <= 16 && value < 1 << count);
        self.pending = (self.pending << count) | value as u32;
        self.n += count;
        while self.n >= 8 {
            if self.out.len() >= self.limit {
                return Err(Error::ResourceLimit {
                    resource: "LH5 packed bytes",
                    limit: self.limit,
                    actual: self.out.len() + 1,
                });
            }
            self.n -= 8;
            self.out.push((self.pending >> self.n) as u8);
        }
        Ok(())
    }

    fn block(&mut self, tokens: &[(usize, usize)]) -> Result<()> {
        self.put(tokens.len(), 16)?;
        // The alphabet for code lengths consists of 10 and 11, one bit
        // each. This yields lengths 8 and 9 for the 510 LH5 symbols.
        self.put(12, 5)?;
        self.put(0, 9)?;
        self.put(3, 2)?; // omit lengths 3, 4, 5
        self.put(0, 12)?;
        self.put(1, 3)?;
        self.put(1, 3)?;
        self.put(LH5_NC, 9)?;
        for i in 0..LH5_NC {
            self.put(usize::from(i >= 2), 1)?;
        }
        // Fourteen position classes: two 3-bit codes, twelve 4-bit.
        self.put(LH5_NP, 4)?;
        for i in 0..LH5_NP {
            self.put(if i < 2 { 3 } else { 4 }, 3)?;
        }
        for &(symbol, distance) in tokens {
            if symbol < 2 {
                self.put(symbol, 8)?;
            } else {
                self.put(symbol + 2, 9)?;
            }
            if distance != 0 {
                let d = distance - 1;
                let class = (usize::BITS - d.leading_zeros()) as usize;
                if class < 2 {
                    self.put(class, 3)?;
                } else {
                    self.put(class + 2, 4)?;
                }
                if class != 0 {
                    self.put(d - (1 << (class - 1)), class - 1)?;
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn packed(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut bits = Bits {
        out: Vec::new(),
        pending: 0,
        n: 0,
        limit,
    };
    let mut last = vec![usize::MAX; 65536];
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let mut len = 0;
        let mut distance = 0;
        if let Some(&[a, b, c]) = data[at..].first_chunk::<3>() {
            let key = ((usize::from(a) * 257) ^ (usize::from(b) * 17) ^ usize::from(c)) & 0xffff;
            let previous = std::mem::replace(&mut last[key], at);
            if previous < at && at - previous <= LH5_DICSIZ {
                while len < 256 && at + len < data.len() && data[at + len] == data[previous + len] {
                    len += 1;
                }
                distance = at - previous;
            }
        }
        if len >= 3 {
            tokens.push((len + LH5_THRESHOLD_BASE, distance));
            at += len;
        } else {
            tokens.push((usize::from(data[at]), 0));
            at += 1;
        }
        if tokens.len() == 16384 || at == data.len() {
            bits.block(&tokens)?;
            tokens.clear();
        }
    }
    if bits.n != 0 {
        bits.put(0, 8 - bits.n)?;
    }
    Ok(bits.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encodes_overlap_long_distances_block_transitions_and_limited_output() {
        let mut x = 92u32;
        let mut bytes: Vec<_> = (0..36000)
            .map(|_| {
                x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                (x >> 24) as u8
            })
            .collect();
        bytes.extend_from_within(bytes.len() - 8192..);
        bytes.extend([0; 9000]);
        bytes.extend((0..=255).cycle().take(700));
        let coded = packed(&bytes, bytes.len() * 2).unwrap();
        assert_eq!(decode_lh5_data(&coded, bytes.len()).unwrap(), bytes);
        assert!(matches!(
            packed(&bytes, coded.len() - 1),
            Err(Error::ResourceLimit { .. })
        ));
    }
}
