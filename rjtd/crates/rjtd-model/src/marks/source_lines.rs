use crate::*;
#[cfg(all(test, feature = "rendering"))]
pub(crate) use rjtd_core::layout_mark::line_mark::COUNT_OFFSET as LINE_MARK_BE_DELTA_COUNT_OFFSET;
use rjtd_core::layout_mark::line_mark::LineMarkDeltas;
#[cfg(feature = "rendering")]
pub(crate) use rjtd_core::layout_mark::line_mark::{
    HEADER_BYTES as LINE_MARK_BE_DELTA_HEADER_BYTES,
    RECORD_BYTES as LINE_MARK_BE_DELTA_RECORD_BYTES,
};

pub(crate) fn shanai_lan_line_mark_intervals(
    document: &Document,
) -> Vec<ShanaiLanLineMarkInterval> {
    let Some(bytes) = document
        .raw_streams()
        .iter()
        .find(|stream| stream.name() == "/LineMark")
        .map(RawStream::bytes)
    else {
        return Vec::new();
    };
    shanai_lan_line_mark_intervals_from_bytes(bytes)
}

#[cfg(feature = "rendering")]
pub(crate) fn shanai_lan_line_mark_profile(document: &Document) -> &'static str {
    document
        .raw_streams()
        .iter()
        .find(|stream| stream.name() == "/LineMark")
        .map(RawStream::bytes)
        .map(shanai_lan_line_mark_profile_from_bytes)
        .unwrap_or(SHANAI_LAN_LINE_MARK_PROFILE_ABSENT)
}

#[cfg(feature = "rendering")]
pub(crate) fn shanai_lan_line_mark_profile_from_bytes(bytes: &[u8]) -> &'static str {
    if !shanai_lan_line_mark_intervals_from_bytes(bytes).is_empty() {
        return SHANAI_LAN_LINE_MARK_PROFILE_BE_DELTA_V1;
    }
    if utf16le_ascii_contains(bytes, "MacrosStreamStyle") {
        return SHANAI_LAN_LINE_MARK_PROFILE_MACRO_STYLE;
    }
    SHANAI_LAN_LINE_MARK_PROFILE_UNPARSED
}

pub(crate) fn shanai_lan_line_mark_intervals_from_bytes(
    bytes: &[u8],
) -> Vec<ShanaiLanLineMarkInterval> {
    let deltas = LineMarkDeltas::new(bytes);
    if deltas.complete_count().is_none() {
        return Vec::new();
    }
    deltas.intervals().collect()
}

#[cfg(feature = "rendering")]
pub(crate) fn shanai_lan_line_mark_for_header(
    intervals: &[ShanaiLanLineMarkInterval],
    header: &ShanaiLanLineHeader,
) -> Option<ShanaiLanLineMarkInterval> {
    let unit = header.start / 2;
    intervals
        .iter()
        .copied()
        .find(|interval| interval.unit_start <= unit && unit < interval.unit_end)
}

#[cfg(feature = "rendering")]
pub(crate) fn shanai_lan_line_header_at(
    bytes: &[u8],
    offset: usize,
) -> Option<ShanaiLanLineHeader> {
    if !offset.is_multiple_of(2) || !bytes.get(offset..)?.starts_with(&[0, 0x1c, 0, 0x30]) {
        return None;
    }
    let record = rjtd_core::document_text::DocumentTextRecord::at(bytes, offset / 2)?;
    let end = record.source_span().byte_end();
    let raw: &[[u8; 2]; 12] = bytes[offset..end].as_chunks::<2>().0.try_into().ok()?;
    ShanaiLanLineHeader::from_framed_words(raw.map(u16::from_be_bytes), offset, end)
}

#[cfg(feature = "rendering")]
impl ShanaiLanLineHeader {
    /// Only call with a complete frame from the core scanner.
    fn from_framed_words(words: [u16; 12], offset: usize, end: usize) -> Option<Self> {
        // The class and echoed length come from the common framing check.
        // Both observed variants carry a zero at w7. w6 stays opaque.
        if !matches!(words[6], 0 | 0x00ff) || words[7] != 0 {
            return None;
        }
        Some(ShanaiLanLineHeader {
            offset_units: words[4],
            extent_units: words[5],
            font_size_units: words[2],
            raw_words: words,
            start: offset,
            end,
        })
    }
}

#[cfg(feature = "rendering")]
impl DocumentTextFlow {
    pub(crate) fn cell_line_headers(
        &self,
        range: std::ops::Range<usize>,
    ) -> impl Iterator<Item = ShanaiLanLineHeader> {
        self.events_overlapping(range.clone())
            .filter_map(move |event| {
                if event.record_class() != Some(0x0030)
                    || event.unit_start() < range.start
                    || event.unit_end() > range.end
                {
                    return None;
                }
                ShanaiLanLineHeader::from_framed_words(
                    event.raw_words().try_into().ok()?,
                    event.source_span().byte_start(),
                    event.source_span().byte_end(),
                )
            })
    }
}

#[cfg(feature = "rendering")]
pub(crate) fn line_mark_be_delta_record_byte_offset(record_index: usize) -> usize {
    LINE_MARK_BE_DELTA_HEADER_BYTES + record_index * LINE_MARK_BE_DELTA_RECORD_BYTES
}

#[cfg(feature = "rendering")]
pub(crate) fn line_mark_be_delta_record_word_index(record_index: usize) -> usize {
    line_mark_be_delta_record_byte_offset(record_index) / 2
}

#[cfg(feature = "rendering")]
pub(crate) const SHANAI_LAN_LINE_MARK_PROFILE_ABSENT: &str = "absent";

#[cfg(feature = "rendering")]
pub(crate) const SHANAI_LAN_LINE_MARK_PROFILE_BE_DELTA_V1: &str = "be16-delta-v1";

#[cfg(feature = "rendering")]
pub(crate) const SHANAI_LAN_LINE_MARK_PROFILE_MACRO_STYLE: &str = "macro-stream-style-reference";

#[cfg(feature = "rendering")]
pub(crate) const SHANAI_LAN_LINE_MARK_PROFILE_UNPARSED: &str = "unparsed";
