//! The supported Ssmg directory profiles. Storage indices are not text offsets.
use super::*;
use crate::{Error, Result};

#[derive(Clone, Copy)]
pub(in crate::document_text) struct Part<'a> {
    pub start: usize, // physical unit, excluding the TextV header
    pub units: usize,
    pub styles: &'a [u8],
    padding: &'a [u8],
}

pub(in crate::document_text) enum Storage<'a> {
    Flat,
    Named,
    Indexed(&'a [u8], &'a [u8]),
}

fn invalid() -> Error {
    Error::InvalidData("inconsistent DocumentText allocation".into())
}

fn padding(bytes: &[u8], end: usize) -> Result<&[u8]> {
    let next = START + (end - START).div_ceil(BLOCK) * BLOCK;
    bytes.get(end..next).ok_or_else(invalid)
}

pub(in crate::document_text) fn parts(bytes: &[u8]) -> Result<(Storage<'_>, Vec<Part<'_>>)> {
    if super::super::has_named_text_segment(bytes) {
        let range = super::super::sheet_text_range(bytes)?;
        let (storage, end, padding) = if bytes[8..START] == [0; 12] {
            (Storage::Flat, bytes.len(), &[][..])
        } else {
            let list = directory(bytes, 1).ok_or_else(invalid)?;
            let part = &list[0];
            if part.id != 0 || part.start != START {
                return Err(invalid());
            }
            let end = START + part.len;
            (Storage::Named, end, padding(bytes, end)?)
        };
        return Ok((
            storage,
            vec![Part {
                start: range.start,
                units: range.len(),
                styles: bytes.get(range.end * 2..end).ok_or_else(invalid)?,
                padding,
            }],
        ));
    }
    let parts = qlst_parts(bytes).ok_or(Error::Unsupported(
        "DocumentText without a complete ordered TextV or QLST body",
    ))?;
    let (n, first) = qlst_index(bytes).ok_or_else(invalid)?;
    let last = first + 16 + n * 8;
    let mut result = Vec::with_capacity(n);
    for (span, end) in parts {
        result.push(Part {
            start: span.unit_start(),
            units: span.unit_end() - span.unit_start(),
            styles: bytes.get(span.byte_end()..end).ok_or_else(invalid)?,
            padding: padding(bytes, end)?,
        });
    }
    Ok((
        Storage::Indexed(&bytes[first..last], padding(bytes, last)?),
        result,
    ))
}

fn number(n: usize) -> Result<[u8; 4]> {
    Ok(u32::try_from(n).map_err(|_| invalid())?.to_be_bytes())
}

fn push_part(
    out: &mut Vec<u8>,
    part: &[u8],
    padding: &[u8],
    id: usize,
    limit: usize,
) -> Result<Vec<u8>> {
    let first = (out.len() - START) / BLOCK;
    let count = part.len().div_ceil(BLOCK);
    let end = out
        .len()
        .checked_add(count.checked_mul(BLOCK).ok_or_else(invalid)?)
        .ok_or_else(invalid)?;
    super::super::write::check_limit(end, limit)?;
    out.extend_from_slice(part);
    // Padding belongs to the segment, not the visible text. Preserve its
    // exact prefix, and only consume zero fill if the payload grows.
    let retained = padding.len().min(end - out.len());
    if padding[retained..].iter().any(|&v| v != 0) {
        return Err(Error::Unsupported("discarding opaque DocumentText padding"));
    }
    out.extend(&padding[..retained]);
    out.resize(end, 0);
    let mut record = Vec::new();
    for value in [id, 0, part.len(), count, count]
        .into_iter()
        .chain(first..first + count)
    {
        record.extend(number(value)?);
    }
    Ok(record)
}

// For a named segment the twelve TextV bytes belong to its allocation.
// In a QLST, the unit counts live in a separate terminal allocation, ID 0.
pub(in crate::document_text) fn pack(
    storage: Storage<'_>,
    parts: &[Part<'_>],
    payloads: Vec<(usize, Vec<u8>)>,
    limit: usize,
) -> Result<Vec<u8>> {
    let mut out = DOCUMENT_TEXT_MAGIC.to_vec();
    out.resize(START, 0);
    let mut entries = Vec::new();
    match storage {
        Storage::Named | Storage::Flat => {
            let (units, payload) = &payloads[0];
            let mut named = super::super::TEXT_SEGMENT_NAME.to_vec();
            named.extend(number(*units)?);
            named.extend(payload);
            if matches!(storage, Storage::Flat) {
                super::super::write::check_limit(START + named.len(), limit)?;
                out.extend(named);
                return Ok(out);
            }
            entries.push(push_part(&mut out, &named, parts[0].padding, 0, limit)?);
        }
        Storage::Indexed(bytes, pad) => {
            let mut index = bytes.to_vec();
            for (i, (units, payload)) in payloads.into_iter().enumerate() {
                if units == 0 {
                    return Err(Error::Unsupported("removing an entire QLST part"));
                }
                let at = 12 + i * 8;
                index[at..at + 4].copy_from_slice(&number(units)?);
                entries.push(push_part(
                    &mut out,
                    &payload,
                    parts[i].padding,
                    i + 1,
                    limit,
                )?);
            }
            entries.insert(0, push_part(&mut out, &index, pad, 0, limit)?);
        }
    }
    let blocks = (out.len() - START) / BLOCK;
    out[8..12].copy_from_slice(&number(entries.len())?);
    out[12..16].copy_from_slice(&number(BLOCK)?);
    out[16..20].copy_from_slice(&number(blocks)?);
    for entry in entries {
        super::super::write::check_limit(out.len().saturating_add(entry.len()), limit)?;
        out.extend(entry);
    }
    super::super::write::check_limit(out.len().saturating_add(4), limit)?;
    out.extend([0; 4]);
    Ok(out)
}

pub(in crate::document_text) fn new_named(
    units: usize,
    payload: Vec<u8>,
    limit: usize,
) -> Result<Vec<u8>> {
    let empty = Part {
        start: 16,
        units: 0,
        styles: &[],
        padding: &[],
    };
    pack(Storage::Named, &[empty], vec![(units, payload)], limit)
}

// Reorder complete indexed allocations into a private copy. Every text
// extent, local style tail and padding byte moves with its own part. No
// unallocated or multiply owned block is admitted by qlst_segments.
pub(in crate::document_text) struct OrderedBody {
    pub bytes: Vec<u8>,
    pub positions: Vec<(std::ops::Range<usize>, usize)>,
}

pub(in crate::document_text) fn order_indexed(data: &[u8]) -> Option<OrderedBody> {
    let (count, index) = qlst_index(data)?;
    let parts = qlst_segments(data)?;
    if parts.len() != count
        || parts.iter().all(|(p, _)| p.contiguous()) && parts.is_sorted_by_key(|(p, _)| p.start)
    {
        return None;
    }
    let table = START + word(data, 16)? * BLOCK;
    let mut slot = table + 20 + (table - index) / BLOCK * 4;
    let mut next = START;
    let mut bytes = data.to_vec();
    let mut positions: Vec<(std::ops::Range<usize>, usize)> = Vec::new();
    for (part, mut units) in parts {
        slot += 20;
        let first = positions.len();
        for block in part.blocks() {
            let from = START + block * BLOCK;
            bytes
                .get_mut(next..next + BLOCK)?
                .copy_from_slice(data.get(from..from + BLOCK)?);
            bytes
                .get_mut(slot..slot + 4)?
                .copy_from_slice(&number((next - START) / BLOCK).ok()?);
            if units > 0 {
                let start = from / 2;
                let take = units.min(BLOCK / 2);
                if positions.len() > first && positions.last()?.0.end == start {
                    positions.last_mut()?.0.end += take;
                } else {
                    positions.push((start..start + take, next / 2));
                }
                units -= take;
            }
            slot += 4;
            next += BLOCK;
        }
    }
    if next != index || slot != data.len() - 4 {
        return None;
    }
    positions.sort_unstable_by_key(|(range, _)| range.start);
    Some(OrderedBody { bytes, positions })
}
