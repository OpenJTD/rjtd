//! Plain header/footer text and the modern page-number switch.
//! Header slots and view policy are verified and written together.
use super::*;
use crate::document_text::running_number_setting;
use layout::record;
use rjtd_core::header_stream::{
    HEADER_PATH, RUNNING_FORMAT, SLOT_FORMAT, SLOT_STYLE, create_header_text_slots,
};
use rjtd_core::style_stream::{DOCUMENT_VIEW_STYLES_PATH as VIEW, summarize_style_stream};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JtdRunningText<'a> {
    pub header: &'a str,
    pub footer: &'a str,
    pub even_header: &'a str,
    pub even_footer: &'a str,
    pub facing: bool,
    pub hide_first: bool,
    pub numbers: bool,
}
impl<'a> JtdRunningText<'a> {
    fn slots(&self) -> Vec<(u32, &'a str)> {
        [
            (0, "- ? -"),
            (1, self.header),
            (2, self.even_header),
            (5, self.footer),
            (6, self.even_footer),
        ]
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .collect()
    }
}
fn unsupported() -> Error {
    Error::Unsupported("unsupported JTD running-text profile")
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Policy {
    facing: bool,
    hide: bool,
    numbers: bool,
}
fn view_end(data: &[u8]) -> Option<usize> {
    if !data.starts_with(&[0, 1, 0, 2, 0x10, 0]) || data.len() > 65536 {
        return None;
    }
    let end = 6usize.checked_add(u32::from_be_bytes(data.get(6..10)?.try_into().ok()?) as usize)?;
    (end >= 10 && data.get(end..end + 4)? == [255, 255, 0, 0]).then_some(end)
}
fn flag7(complex: bool) -> [u8; 11] {
    [
        0x84,
        7,
        0,
        0,
        0x84,
        if complex { 0x3b } else { 0x0b },
        7,
        5,
        1,
        1,
        0,
    ]
}
fn flag11(hide: bool) -> &'static [u8] {
    if hide {
        &[2, 0, 0, 0, 1, 0, 0x10, 0, 0]
    } else {
        &[0, 0, 0x10, 0, 0]
    }
}
impl Policy {
    fn location(self, group: u16, distance: u16) -> Result<Vec<u8>> {
        let (mode, align) = if self.facing { (3, 2) } else { (0, 1) };
        let mut out = match group {
            // The viewer uses the placement record to draw the number.
            // Keep the distance and centre style for the next toggle.
            0x31 if self.numbers => vec![3, 0, 9, 1],
            0x31 => vec![3, 0, 8],
            0x32 => vec![3, mode, 11, align, 0],
            0x33 if self.facing => vec![3, mode, 11, 3, 0],
            0x33 => vec![3, 0, 10, 0],
            0x36 => vec![3, mode, 25, align, 0, 100],
            0x37 if self.facing => vec![3, mode, 25, 3, 0, 100],
            0x37 => vec![3, 0, 24, 0, 100],
            _ => return Err(unsupported()),
        };
        out.extend(distance.to_be_bytes());
        Ok(out)
    }
    pub(super) fn view(self, setup: JtdPageSetup, family: u16) -> Result<Vec<u8>> {
        let mut out = setup.view(None, family)?;
        out.truncate(out.len() - 4);
        out[3] = 2;
        record(&mut out, 0x1007, &flag7(self.facing || self.hide))?;
        record(&mut out, 0x1011, flag11(self.hide))?;
        let [_, _, top, bottom] = setup.margins;
        for group in [0x31, 0x32, 0x33, 0x36, 0x37] {
            let distance = match group {
                0x31 => bottom.saturating_mul(3) / 5,
                0x32 | 0x33 => top / 2,
                _ => bottom / 3,
            }
            .clamp(1, 10000);
            record(&mut out, group * 256 + 4, SLOT_FORMAT)?;
            record(&mut out, group * 256 + 5, SLOT_STYLE)?;
            record(&mut out, group * 256 + 6, &self.location(group, distance)?)?;
            let mut style = [0; 21];
            style[1] = 63;
            style[19] = u8::from(group == 0x31);
            record(&mut out, group * 256 + 7, &style)?;
        }
        let size = (out.len() - 6) as u32;
        out[6..10].copy_from_slice(&size.to_be_bytes());
        out.extend([255, 255, 0, 0]);
        // 0x1002 contains a list of records, not a fixed-size buffer. Zero
        // padding would be read as additional empty records by the viewer.
        let mut settings = Vec::new();
        let mut numbering = [0; 8];
        numbering[3] = 1;
        numbering[7] = 2 * u8::from(self.numbers);
        record(&mut settings, 3, &numbering)?;
        record(&mut settings, 0xffff, &[])?;
        for (key, value) in [(0x1001u16, RUNNING_FORMAT), (0x1002, &settings[..])] {
            out.extend(key.to_be_bytes());
            out.extend((value.len() as u32).to_be_bytes());
            out.extend(value);
        }
        Ok(out)
    }
}

pub(super) fn compact_policy(setup: JtdPageSetup, data: &[u8], family: u16) -> Option<Policy> {
    let end = view_end(data)?;
    let numbers = running_number_setting(data.get(end..)?)?;
    let summary = summarize_style_stream(data);
    let payload = |id| {
        let r = summary.records().iter().find(|r| r.code() == id)?;
        let from = r.offset() + 4;
        data.get(from..from + r.payload_len())
    };
    let policy = Policy {
        facing: *payload(0x3206)?.get(1)? == 3,
        hide: payload(0x1011)?.len() == 9,
        numbers,
    };
    if policy.view(setup, family).ok()? == data {
        return Some(policy);
    }
    // The first Nihime writer used FFFF, a permanently enabled placement
    // and a padded 2026-byte settings list. Match the entire old view,
    // including its zero tail. Never emit this layout on a fresh save.
    if family != 0xffff {
        return None;
    }
    let mut legacy = Policy {
        numbers: true,
        ..policy
    }
    .view(setup, family)
    .ok()?;
    let length = legacy.len() - 20;
    legacy.truncate(length + 16);
    legacy[length..length + 4].copy_from_slice(&2026u32.to_be_bytes());
    legacy[length + 15] = 2 * u8::from(numbers);
    legacy.resize(length + 4 + 2026, 0);
    (legacy == data).then_some(policy)
}

// Existing documents retain all unrelated records and the entire settings
// payload except for the checked page-number switch. Preserve the producer's
// distances when the number is hidden and shown again.
fn update_view(data: &[u8], policy: Policy, initial: [u16; 2]) -> Result<Vec<u8>> {
    let end = view_end(data).ok_or_else(unsupported)?;
    running_number_setting(&data[end..]).ok_or_else(unsupported)?;
    let summary = summarize_style_stream(data);
    let mut changed = std::collections::BTreeSet::new();
    let mut out = data[..10].to_vec();
    let mut cursor = 10;
    for rec in summary.records() {
        let key = rec.code();
        if cursor != rec.offset() {
            return Err(unsupported());
        }
        let stop = cursor + 4 + rec.payload_len();
        let value = data.get(cursor + 4..stop).ok_or_else(unsupported)?;
        let value = match key {
            0x1007 if value == flag7(false) || value == flag7(true) => {
                flag7(policy.facing || policy.hide).to_vec()
            }
            0x1011 if value == flag11(false) || value == flag11(true) => {
                flag11(policy.hide).to_vec()
            }
            0x3106 => {
                let ([3, 0, 9, 1, hi, lo] | [3, 0, 8, hi, lo]) = value else {
                    return Err(unsupported());
                };
                let d = u16::from_be_bytes([*hi, *lo]);
                if !(1..=10000).contains(&d) {
                    return Err(unsupported());
                }
                policy.location(0x31, d)?
            }
            0x3206 | 0x3306 | 0x3606 | 0x3706 => {
                let group = key >> 8;
                let d = if value == [3, 0, 8, 0, 0] {
                    initial[usize::from(group >= 0x36)]
                } else {
                    let tail = value
                        .get(value.len().saturating_sub(2)..)
                        .ok_or_else(unsupported)?;
                    let d = u16::from_be_bytes(tail.try_into().map_err(|_| unsupported())?);
                    if !(1..=10000).contains(&d)
                        || ![false, true].into_iter().any(|facing| {
                            Policy { facing, ..policy }
                                .location(group, d)
                                .is_ok_and(|known| known == value)
                        })
                    {
                        return Err(unsupported());
                    }
                    d
                };
                policy.location(group, d)?
            }
            0x1007 | 0x1011 => return Err(unsupported()),
            _ => {
                out.extend(&data[cursor..stop]);
                cursor = stop;
                continue;
            }
        };
        if !changed.insert(key) {
            return Err(unsupported());
        }
        record(&mut out, key, &value)?;
        cursor = stop;
    }
    if changed.len() != 7 || cursor != end {
        return Err(unsupported());
    }
    let size = (out.len() - 6) as u32;
    out[6..10].copy_from_slice(&size.to_be_bytes());
    let next = out.len();
    out.extend(&data[end..]);
    let flag = next + 4 + 6 + RUNNING_FORMAT.len() + 6 + 8;
    out[flag..flag + 4].copy_from_slice(&(2 * u32::from(policy.numbers)).to_be_bytes());
    Ok(out)
}

impl Document {
    /// Update the plain, single-paragraph running slots and global policy
    /// without replacing unrelated view records or section-specific data.
    pub fn prepare_original_running_text(
        &self,
        options: JtdRunningText<'_>,
        limit: usize,
    ) -> Result<Vec<u8>> {
        let source = self.writable_source()?;
        check_size(source.bytes(), limit)?;
        if self.section_source_candidate().is_some() {
            return Err(unsupported());
        }
        let entries = source.directory_entries()?;
        let base = stream_id(&entries, VIEW)?.ok_or_else(unsupported)?;
        let view = read(source, base, limit)?;
        if let Some(id) = stream_id(&entries, HEADER_PATH)? {
            let existing = self.header_text_candidates();
            let old = existing
                .iter()
                .map(|s| (s.slot_id(), s.text()))
                .collect::<Vec<_>>();
            if old.first() != Some(&(0, "- ? -"))
                || old.iter().any(|(id, _)| !matches!(id, 0 | 1 | 2 | 5 | 6))
                || create_header_text_slots(&old).ok_or_else(unsupported)?
                    != read(source, id, limit)?
            {
                return Err(unsupported());
            }
        }
        let slots = options.slots();
        let header = create_header_text_slots(&slots).ok_or_else(unsupported)?;
        let policy = Policy {
            facing: options.facing,
            hide: options.hide_first,
            numbers: options.numbers,
        };
        let new_view = if let Some(setup) = self.compact_page_setup() {
            policy.view(
                setup,
                crate::document_text_text_style::default_font_id(self).ok_or_else(unsupported)?,
            )?
        } else {
            let [_, _, top, bottom] = self
                .page_margins_mm100_candidate()
                .ok_or_else(unsupported)?;
            update_view(
                &view,
                policy,
                [(top / 2).clamp(1, 10000), (bottom / 3).clamp(1, 10000)],
            )?
        };
        let data = self.related_streams(
            &[
                (VIEW.to_owned(), new_view),
                (HEADER_PATH.to_owned(), header),
            ],
            limit,
        )?;
        let check = parse_document(&data)?;
        let result = check
            .running_text_source_candidate()
            .ok_or_else(unsupported)?;
        if result.facing_pages() != options.facing
            || result.suppress_first_page() != options.hide_first
            || result.page_number_enabled() != options.numbers
            || !result
                .slots()
                .iter()
                .map(|s| (s.slot_id(), s.text()))
                .eq(slots)
            || self.plain_text() != check.plain_text()
        {
            return Err(Error::InvalidData(
                "JTD running text did not round trip".into(),
            ));
        }
        Ok(data)
    }
}
