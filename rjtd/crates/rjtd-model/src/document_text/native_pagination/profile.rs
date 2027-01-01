//! Shared native view and PageMark fields. Profile admission stays
//! separate from the units and geometry used by the layout passes.
use super::boundaries::has_recorded_breaks;
use crate::*;

pub(crate) struct BodyView {
    pub(crate) edges: [u16; 4],
    pub(crate) requires_rules: bool,
}

pub(super) fn legacy_edges(margins: &[u8]) -> Option<[u16; 4]> {
    Some(match read_be16_at(margins, 0)? {
        0xf8 | 0x78 | 0xd8 => page_margins_mm100_at(margins, 2)?,
        // Top and bottom with equal left/right insets.
        0xb8 => [
            read_be16_at(margins, 6)?,
            read_be16_at(margins, 6)?,
            read_be16_at(margins, 2)?,
            read_be16_at(margins, 4)?,
        ],
        _ => return None,
    })
}

pub(super) fn checked_pitch(record: &[u8], font: u16) -> Option<u32> {
    let pitch = u32::from(font) + u32::from(read_be16_at(record, 28)?);
    (read_be16_at(record, 38)? == font && u32::from(read_be16_at(record, 42)?) == pitch)
        .then_some(pitch)
}

pub(super) struct Endpoint {
    pub(super) first_font: u16,
    pub(super) last_top: u32,
}

impl Endpoint {
    pub(super) fn read(record: &[u8], font: u16, pitch: u32) -> Option<Self> {
        let first_font = read_be16_at(record, 20)?;
        if first_font != read_be16_at(record, 26)?
            || read_be16_at(record, 38)? != font
            || u32::from(read_be16_at(record, 42)?) != pitch
        {
            return None;
        }
        Some(Self {
            first_font,
            last_top: read_be32_at(record, 50)?,
        })
    }
}
// Keep these legacy view profiles local to rendering. A conflicting
// section style, imposition or a missing second sheet disqualifies them.
pub(crate) fn body_view(doc: &Document) -> Option<BodyView> {
    let line = raw_stream_bytes(doc, "/LineMark")?;
    let version = read_be16_at(line, 0)?;
    if !matches!(version, 0x0908 | 0x0909 | 0x090f | 0x0912)
        || doc.metadata().saved_logical_page_count_candidate()? < 2
        || doc
            .unknown_styles()
            .iter()
            .any(|s| s.name() == Some(PAGE_LAYOUT_STYLE_PATH))
        || doc.document_text_flow()?.source_span().unit_start()
            != rjtd_core::layout_mark::line_mark::BASE_UNIT
    {
        return None;
    }
    let paper = raw_stream_bytes(doc, "/PaperMark")?;
    if read_be32_at(paper, 12)? != 0
        || read_be32_at(paper, 16)? != 0x10010
        || read_be32_at(paper, 20)? != 1
        || !matches!(read_be32_at(paper, 24)?, 0x10000 | 0x10010)
    {
        return None;
    }
    let bytes = crate::document_text_text_style::document_view_style_payload(doc, 0x1002)?;
    // Validate the entire view record, including the spare fourth word
    // in symmetric profiles, before using its active edges.
    page_margins_mm100_at(bytes, 2)?;
    let [left, right, top, bottom] = legacy_edges(bytes)?;
    let [mark] = doc.page_marks() else {
        return None;
    };
    let requires_rules = match (version, mark.family(), bytes.len(), read_be16_at(bytes, 0)?) {
        (0x0912, "fixed84", 32, 0xb8) if bytes[10] == 0x40 => false,
        (0x0908 | 0x0909, "fixed84", 40, 0x78) if bytes[10] == 0x40 => true,
        (0x090f, "count-plus-one-trim2", 38, 0xf8) if bytes[12] == 0x41 => false,
        _ => return None,
    };
    let (w, h) = doc.page_size_mm100_candidate()?;
    if w >= h || u32::from(left) + u32::from(right) >= w || u32::from(top) + u32::from(bottom) >= h
    {
        return None;
    }
    has_recorded_breaks(doc).then_some(BodyView {
        edges: [left, right, top, bottom],
        requires_rules,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_margin_order_depends_on_the_mask() {
        let mut view = [0, 0xf8, 0, 10, 0, 20, 0, 30, 0, 40];
        assert_eq!(legacy_edges(&view), Some([30, 40, 10, 20]));
        view[1] = 0xb8;
        assert_eq!(legacy_edges(&view), Some([30, 30, 10, 20]));
        assert_eq!(legacy_edges(&view[..7]), None);
        view[1] = 0;
        assert_eq!(legacy_edges(&view), None);
    }

    #[test]
    fn page_pitch_and_endpoint_require_independent_agreement() {
        let mut record = [0u8; 84];
        for (at, value) in [(20, 500u16), (26, 500), (28, 120), (38, 400), (42, 520)] {
            record[at..at + 2].copy_from_slice(&value.to_be_bytes());
        }
        record[50..54].copy_from_slice(&1040u32.to_be_bytes());
        let pitch = checked_pitch(&record, 400).unwrap();
        let end = Endpoint::read(&record, 400, pitch).unwrap();
        assert_eq!((pitch, end.first_font, end.last_top), (520, 500, 1040));
        assert!(Endpoint::read(&record[..53], 400, pitch).is_none());
        assert!(Endpoint::read(&record, 400, 519).is_none());
        assert!(checked_pitch(&record, 401).is_none());
        record[27] ^= 1;
        assert!(Endpoint::read(&record, 400, pitch).is_none());
        record[29] ^= 1;
        assert!(checked_pitch(&record, 400).is_none());
    }
}
