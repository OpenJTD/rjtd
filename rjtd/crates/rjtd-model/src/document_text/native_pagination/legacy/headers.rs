//! Running title panels on the recorded two-up landscape sheet. The
//! right-hand full-width space still owns a painted background.
use super::*;
use rjtd_core::header_stream::{HEADER_PATH, panel_header_text_candidates};

impl DocumentCore {
    pub(crate) fn recorded_header_panels(&self, page: usize) -> Option<Vec<NativeRunningText>> {
        if page != 1
            || self.pages.len() != 1
            || self.recorded_layout.is_none()
            || !self.page_layout.landscape()
        {
            return None;
        }
        let doc = &self.document;
        let mut streams = doc.raw_streams().iter().filter(|s| s.name() == HEADER_PATH);
        let slots = panel_header_text_candidates(streams.next()?.bytes())?;
        let sheet = Sheet::read(doc)?;
        if streams.next().is_some()
            || !matches!(sheet.columns, 2 | 4)
            || document_view_style_payload(doc, 0x1007)?
                != [0x84, 7, 0, 0, 0x84, 0x3a, 7, 5, 1, 1, 0]
            || document_view_style_payload(doc, 0x3106)? != [3, 1, 8, 0, 0]
        {
            return None;
        }
        let [3, 2, 11, 2, 0, a, b] = document_view_style_payload(doc, 0x3206)? else {
            return None;
        };
        if document_view_style_payload(doc, 0x3306)? != [3, 2, 11, 3, 0, *a, *b] {
            return None;
        }
        let top = u32::from(u16::from_be_bytes([*a, *b]));
        let styles = spacing::indexed_styles(doc)?;
        let title = styles.get(&5)?;
        let unique = |code| {
            let mut records = title.subrecords().iter().filter(|s| s.code() == code);
            let payload = records.next()?.payload();
            records.next().is_none().then_some(payload)
        };
        // Preserve the observed style profile exactly except for the em size.
        // Other color or decoration settings have not been interpreted.
        let metrics = unique(0x5004)?;
        if metrics.get(..5)? != [0, 0, 0x5f, 0, 0]
            || metrics.get(7..)?
                != [
                    0, 3, 0xff, 0xfe, 0xff, 0xfe, 0xff, 0xfd, 0x80, 0, 0xb3, 0, 0, 0, 0x80, 0,
                    0x80, 0, 0, 0x14, 0x13, 0, 0, 0, 0x10, 0x80, 0, 0, 0, 0, 0, 0,
                ]
        {
            return None;
        }
        let em = u32::from(read_be16_at(metrics, 5)?);
        let width = sheet.body_width.checked_sub(sheet.gap)? / 2;
        if em == 0
            || top + em > sheet.top
            || unique(0x5007)? != [2, 2, 1, 1]
            || unique(0x500b)?
                != [
                    0, 0, 1, 0, 0, 0, 15, 0, 1, 0, 0, 0, 16, 0, 4, 0, 100, 0, 0, 0, 0, 0, 0, 0, 32,
                    0, 1, 0, 0, 0, 48, 0, 2, 0, 0, 0, 0, 0,
                ]
            || text_display_column_width(slots[0].text()) as u32 * em > width * 2
        {
            return None;
        }
        let px = hundredth_millimeters_to_css_px;
        Some(
            slots
                .into_iter()
                .enumerate()
                .map(|(j, slot)| {
                    let x = sheet.left + j as u32 * (width + sheet.gap);
                    NativeRunningText::panel(slot, px(x), px(top), px(width), px(em))
                })
                .collect(),
        )
    }
}
