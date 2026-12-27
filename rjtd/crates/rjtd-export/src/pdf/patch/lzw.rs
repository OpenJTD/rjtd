//! PDF LZWDecode with the default EarlyChange=1 and MSB-first packing.
//! Only the rebuilt drawing stream needs encoding. Images and font programs
//! already have independent filters and are never decoded or recompressed.
use std::collections::HashMap;

const CLEAR: u16 = 256;
const END: u16 = 257;
const FIRST: u16 = 258;

pub(super) fn encode(input: &[u8]) -> Vec<u8> {
    let mut codes = Codes::default();
    codes.push(CLEAR, 9);
    let mut width = 9;
    if let Some((&first, rest)) = input.split_first() {
        let mut table = HashMap::with_capacity(4096);
        let mut prefix = u16::from(first);
        let mut next = FIRST;
        for &byte in rest {
            if let Some(&code) = table.get(&(prefix, byte)) {
                prefix = code;
                continue;
            }
            codes.push(prefix, width);
            table.insert((prefix, byte), next);
            prefix = u16::from(byte);
            next += 1;
            // The encoder's dictionary is one entry ahead of the reader.
            if next == 1 << width {
                if width == 12 {
                    codes.push(CLEAR, width);
                    table.clear();
                    next = FIRST;
                    width = 9;
                } else {
                    width += 1;
                }
            }
        }
        codes.push(prefix, width);
        // Reading the last phrase can widen the end code too.
        if width < 12 && next + 1 == 1 << width {
            width += 1;
        }
    }
    codes.push(END, width);
    if codes.pending > 0 {
        codes.bytes.push((codes.bits << (8 - codes.pending)) as u8);
    }
    codes.bytes
}

#[derive(Default)]
struct Codes {
    bytes: Vec<u8>,
    bits: u32,
    pending: u8,
}

impl Codes {
    fn push(&mut self, code: u16, width: u8) {
        self.bits = (self.bits << width) | u32::from(code);
        self.pending += width;
        while self.pending >= 8 {
            self.pending -= 8;
            self.bytes.push((self.bits >> self.pending) as u8);
        }
    }
}

#[test]
fn packs_dictionary_references_and_widens_end_code() {
    // 9-bit codes: clear, A, B, AB, ABA, end.
    assert_eq!(
        encode(b"ABABABA"),
        [0x80, 0x10, 0x48, 0x50, 0x28, 0x24, 0x04]
    );
    // Clear and 254 distinct literal bytes, then a 10-bit end code.
    let encoded = encode(&(0..=253).collect::<Vec<u8>>());
    assert_eq!(encoded.len(), (255_usize * 9 + 10).div_ceil(8));
    assert!(encoded.ends_with(&[0x80, 0x80]));
}
