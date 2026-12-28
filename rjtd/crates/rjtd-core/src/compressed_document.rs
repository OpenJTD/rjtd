use crate::lha::decompress_lh5_member_with_budget;
use crate::{DecompressionBudget, Error, ParseLimits, Result};

pub const JUST_COMPRESSED_DOCUMENT_MAGIC: &[u8] = b"\x26\0JustCompressedDocument";
const LH5_METHOD: &[u8; 5] = b"-lh5-";

pub fn is_just_compressed_document(data: &[u8]) -> bool {
    data.starts_with(JUST_COMPRESSED_DOCUMENT_MAGIC)
}

pub fn decompress_just_compressed_document(data: &[u8]) -> Result<Vec<u8>> {
    decompress_just_compressed_document_with_limits(data, ParseLimits::DEFAULT)
}

/// Decompresses an already allocated JustCompressedDocument with explicit resource limits.
///
/// Per-member LH5 output and every member reached by this call's total budget are limited. The
/// input check occurs after the caller has allocated `data`.
pub fn decompress_just_compressed_document_with_limits(
    data: &[u8],
    limits: ParseLimits,
) -> Result<Vec<u8>> {
    let mut budget = limits.decompression_budget();
    decompress_just_compressed_document_with_budget(data, &mut budget)
}

pub(crate) fn decompress_just_compressed_document_with_budget(
    data: &[u8],
    budget: &mut DecompressionBudget,
) -> Result<Vec<u8>> {
    budget.check_input_size(data.len())?;
    if !is_just_compressed_document(data) {
        return Err(Error::InvalidData(
            "missing JustCompressedDocument marker".into(),
        ));
    }

    let method_offset = data
        .windows(LH5_METHOD.len())
        .position(|window| window == LH5_METHOD)
        .ok_or_else(|| Error::InvalidData("missing -lh5- member marker".into()))?;
    let member_start = method_offset
        .checked_sub(2)
        .ok_or_else(|| Error::InvalidData("invalid -lh5- member marker offset".into()))?;
    Ok(decompress_lh5_member_with_budget(&data[member_start..], budget)?.into_bytes())
}

fn member_crc(bytes: &[u8]) -> u16 {
    let mut value = 0u16;
    for &b in bytes {
        value ^= u16::from(b);
        for _ in 0..8 {
            value = if value & 1 == 0 {
                value >> 1
            } else {
                (value >> 1) ^ 0xa001
            };
        }
    }
    value
}

fn checksum(header: &[u8]) -> u8 {
    header[2..].iter().fold(0u8, |sum, &b| sum.wrapping_add(b))
}

/// Replace a single observed level-1 LH5 member. Preserve the Just wrapper,
/// original member name and header metadata. Refuse extensions, extra members,
/// stale input and malformed checksums rather than guessing how to rebuild them.
pub fn recompress_just_document_with_limit(
    wrapper: &[u8],
    original: &[u8],
    replacement: &[u8],
    limit: usize,
) -> Result<Vec<u8>> {
    let unsupported = || Error::Unsupported("unrecognized JustCompressedDocument member profile");
    if !is_just_compressed_document(wrapper) || !wrapper.starts_with(&[38, 0]) {
        return Err(unsupported());
    }
    let member = wrapper
        .get(38..)
        .filter(|v| v.len() >= 27)
        .ok_or_else(unsupported)?;
    let start = 2 + usize::from(member[0]);
    let header = member.get(..start).ok_or_else(unsupported)?;
    let crc = 22 + usize::from(member[21]);
    let packed = u32::from_le_bytes([member[7], member[8], member[9], member[10]]) as usize;
    if &member[2..7] != LH5_METHOD
        || member[20] != 1
        || start != crc + 5
        || header[crc + 3..] != [0, 0]
        || start.checked_add(packed).and_then(|n| member.get(n..)) != Some(&[0][..])
    {
        return Err(unsupported());
    }
    if checksum(header) != header[1]
        || header[crc..crc + 2] != member_crc(original).to_le_bytes()
        || decompress_just_compressed_document(wrapper)? != original
    {
        return Err(Error::InvalidData(
            "stale or damaged compressed JTD member".into(),
        ));
    }
    let overhead = 38 + start + 1;
    let remaining = limit.checked_sub(overhead).ok_or(Error::ResourceLimit {
        resource: "compressed JTD bytes",
        limit,
        actual: overhead,
    })?;
    let original_size = u32::try_from(replacement.len()).map_err(|_| unsupported())?;
    let coded = crate::lha::encode::packed(replacement, remaining)?;
    let packed_size = u32::try_from(coded.len()).map_err(|_| unsupported())?;
    let mut result = wrapper[..38 + start].to_vec();
    let header = &mut result[38..];
    header[7..11].copy_from_slice(&packed_size.to_le_bytes());
    header[11..15].copy_from_slice(&original_size.to_le_bytes());
    header[crc..crc + 2].copy_from_slice(&member_crc(replacement).to_le_bytes());
    header[1] = checksum(header);
    result.extend(coded);
    result.push(0);
    if decompress_just_compressed_document(&result)? != replacement {
        return Err(Error::InvalidData(
            "recompressed JTD did not round trip".into(),
        ));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::{
        JUST_COMPRESSED_DOCUMENT_MAGIC, decompress_just_compressed_document_with_limits,
        is_just_compressed_document,
    };
    use crate::{Error, ParseLimits};

    #[test]
    fn detects_just_compressed_document_payload() {
        assert!(is_just_compressed_document(
            b"\x26\0JustCompressedDocument\0payload"
        ));
        assert!(!is_just_compressed_document(b"DocumentText"));
    }

    #[test]
    fn validates_single_member_crc_header_and_output_before_recompression() {
        use super::{
            checksum, decompress_just_compressed_document, member_crc,
            recompress_just_document_with_limit as rewrite,
        };
        let input = b"123456789";
        assert_eq!(member_crc(input), 0xbb3d);
        let packed = crate::lha::encode::packed(input, 1024).unwrap();
        let mut wrapper = JUST_COMPRESSED_DOCUMENT_MAGIC.to_vec();
        wrapper.resize(38, 0);
        let mut header = vec![0; 28];
        header[0] = 26;
        header[2..7].copy_from_slice(b"-lh5-");
        header[7..11].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        header[11..15].copy_from_slice(&(input.len() as u32).to_le_bytes());
        header[20..23].copy_from_slice(&[1, 1, b'A']);
        header[23..25].copy_from_slice(&member_crc(input).to_le_bytes());
        header[1] = checksum(&header);
        wrapper.extend(header);
        wrapper.extend(packed);
        wrapper.push(0);
        let new = b"replacement".repeat(100);
        let result = rewrite(&wrapper, input, &new, 2048).unwrap();
        assert_eq!(decompress_just_compressed_document(&result).unwrap(), new);
        assert_eq!(&result[..38], &wrapper[..38]);
        assert_eq!(&result[38 + 20..38 + 23], &[1, 1, b'A']);
        assert!(rewrite(&wrapper, input, &new, result.len() - 1).is_err());
        assert!(rewrite(&wrapper, b"stale", &new, 2048).is_err());
        for cut in [1, 38, 60, 65, wrapper.len() - 1] {
            assert!(rewrite(&wrapper[..cut], input, &new, 2048).is_err());
        }
        for field in [0, 1, 20, 21, 23, 26] {
            let mut changed = wrapper.clone();
            changed[38 + field] ^= 1;
            if field != 1 {
                changed[39] = checksum(&changed[38..66]);
            }
            assert!(rewrite(&changed, input, &new, 2048).is_err());
        }
        wrapper.push(0);
        assert!(rewrite(&wrapper, input, &new, 2048).is_err());
    }

    #[test]
    fn rejects_oversized_wrapper_before_scanning_for_lh5_member() {
        let data = [JUST_COMPRESSED_DOCUMENT_MAGIC, b"tail"].concat();
        let limit = data.len() - 1;

        let result = decompress_just_compressed_document_with_limits(
            &data,
            ParseLimits::DEFAULT.with_max_input_bytes(limit),
        );

        assert_eq!(
            result,
            Err(Error::ResourceLimit {
                resource: "input bytes",
                limit,
                actual: data.len(),
            })
        );
    }
}
