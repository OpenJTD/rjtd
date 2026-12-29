//! Modern view groups and saved line plans. Paper orientation is independent
//! of writing direction. Preserve printer-specific bytes on source edits.
use super::*;
use crate::{WritingMode, document_text_text_style::default_font_id};
use rjtd_core::font_stream::FONT_STREAM_PATH;
use rjtd_core::style_stream::{DOCUMENT_VIEW_STYLES_PATH as VIEW, PAGE_LAYOUT_STYLE_PATH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JtdPageSetup {
    /// Oriented paper size in hundredths of a millimetre.
    pub size: [u16; 2],
    /// Left, right, top and bottom in hundredths of a millimetre.
    pub margins: [u16; 4],
    pub vertical: bool,
}

const PROFILE: &str = "unsupported JTD page style profile";
fn unsupported() -> Error {
    Error::Unsupported(PROFILE)
}
pub(super) fn record(out: &mut Vec<u8>, tag: u16, bytes: &[u8]) -> Result<()> {
    out.extend(tag.to_be_bytes());
    out.extend(
        u16::try_from(bytes.len())
            .map_err(|_| unsupported())?
            .to_be_bytes(),
    );
    out.extend(bytes);
    Ok(())
}
impl JtdPageSetup {
    fn validate(self) -> Result<()> {
        let [w, h] = self.size;
        let [l, r, t, b] = self.margins;
        if !self.size.iter().all(|v| (5000..=50000).contains(v))
            || l.saturating_add(r) >= w
            || t.saturating_add(b) >= h
        {
            return Err(unsupported());
        }
        Ok(())
    }

    fn margin(self) -> Vec<u8> {
        let [l, r, t, b] = self.margins;
        let mut m = vec![0, 0xd8];
        for v in [t, b, l, r] {
            m.extend(v.to_be_bytes());
        }
        if self.vertical {
            m.extend([0x50, 1]);
        } else {
            m.push(0x40);
        }
        for _ in 0..10 {
            m.extend(700u16.to_be_bytes());
        }
        m.push(0);
        m
    }

    fn paper(self, prev: Option<&[u8]>) -> Result<Vec<u8>> {
        let [width, height] = self.size.map(u32::from);
        let mut data = match prev {
            Some(raw)
                if raw.len() == 267
                    && raw[0] == 14
                    && raw[9..].starts_with(&[1, 4, 1, 0, 0, 0]) =>
            {
                raw.to_vec()
            }
            Some(raw) if raw.len() == 258 && raw.starts_with(&[0, 4, 1, 0, 0, 0]) => {
                let mut v = vec![0; 9];
                v.extend(raw);
                v[9] = 1;
                v
            }
            None => {
                // Generate the observed explicit-size shape without recording
                // an originating printer, locale, memory or file path.
                let mut v = vec![0; 267];
                v[9..12].copy_from_slice(&[1, 4, 1]);
                for i in [135, 163] {
                    v[i..i + 4].copy_from_slice(&width.min(height).to_le_bytes());
                    v[i + 4..i + 8].copy_from_slice(&width.max(height).to_le_bytes());
                }
                v
            }
            _ => return Err(unsupported()),
        };
        data[0] = 14;
        data[1..5].copy_from_slice(&width.to_be_bytes());
        data[5..9].copy_from_slice(&height.to_be_bytes());
        Ok(data)
    }

    pub(super) fn view(self, old: Option<&[u8]>, family: u16) -> Result<Vec<u8>> {
        self.validate()?;
        let mut out = vec![];
        if let Some(bytes) = old {
            if bytes.len() < 14
                || !bytes.starts_with(&[0, 1, 0, 2, 0x10, 0])
                    && !bytes.starts_with(&[0, 1, 0, 0, 0x10, 0])
            {
                return Err(unsupported());
            }
            let end = 10usize
                .checked_add(u32::from_be_bytes(bytes[6..10].try_into().unwrap()) as usize)
                .ok_or_else(unsupported)?;
            let mut group = bytes.get(10..end).ok_or_else(unsupported)?;
            out.extend(&bytes[..10]);
            let size = crate::modern_document_view_size_mm100(bytes);
            if let [0x10, 1, hi, lo, ..] = group {
                let n = usize::from(u16::from_be_bytes([*hi, *lo]));
                let paper = group.get(4..4 + n).ok_or_else(unsupported)?;
                let (w, h) = size.ok_or_else(unsupported)?;
                if self.size.map(u32::from) == [w, h] {
                    record(&mut out, 0x1001, paper)?;
                } else {
                    record(&mut out, 0x1001, &self.paper(Some(paper))?)?;
                }
                group = &group[4 + n..];
            } else if size.is_none() {
                record(&mut out, 0x1001, &self.paper(None)?)?;
            } else {
                return Err(unsupported());
            }
            let [0x10, 2, hi, lo, rest @ ..] = group else {
                return Err(unsupported());
            };
            let n = usize::from(u16::from_be_bytes([*hi, *lo]));
            let payload = rest.get(..n).ok_or_else(unsupported)?;
            crate::view_margin_writing_mode(payload).ok_or_else(unsupported)?;
            record(&mut out, 0x1002, &self.margin())?;
            out.extend(&rest[n..]);
            let len = u32::try_from(out.len() - 10).map_err(|_| unsupported())?;
            out[6..10].copy_from_slice(&len.to_be_bytes());
            out.extend(&bytes[end..]);
        } else {
            out.extend([0, 1, 0, 0, 0x10, 0, 0, 0, 0, 0]);
            record(&mut out, 0x1001, &self.paper(None)?)?;
            record(&mut out, 0x1002, &self.margin())?;
            record(&mut out, 0x100b, &[2, 2, 88, 0, 4, 0, 0, 0, 8])?;
            // In a view default, FFFF does not resolve like a character-run
            // reset. The viewer piles the glyphs at one origin. Bind the ID
            // actually assigned by the font table, not a presumed slot.
            let [hi, lo] = family.to_be_bytes();
            record(
                &mut out,
                0x1006,
                &[
                    31, 0, 0, 1, 203, hi, lo, 255, 254, 255, 254, 255, 253, 3, 0, 2, 0, 13, 0, 0,
                ],
            )?;
            out.extend([255, 255, 0, 0]);
            let len = (out.len() - 10) as u32;
            out[6..10].copy_from_slice(&len.to_be_bytes());
        }
        Ok(out)
    }
}

impl Document {
    fn compact_fonts(
        &self,
        source: &SourceContainer,
        entries: &[CfbDirectoryEntry],
        limit: usize,
    ) -> Result<font::Fonts> {
        let body = crate::document_text_raw_stream(self).ok_or_else(unsupported)?;
        self.register_families(source, entries, body, &["BIZ UDPGothic"], limit)
    }

    // This runs on an edited, newly indexed compact copy. Preserve the
    // existing character font IDs and all streams unrelated to the view.
    pub(super) fn upgrade_legacy_view(&self, limit: usize) -> Result<Vec<u8>> {
        let setup = self.compact_page_setup().ok_or_else(unsupported)?;
        if default_font_id(self) != Some(0xffff) {
            return Err(unsupported());
        }
        let source = self.writable_source()?;
        let entries = source.directory_entries()?;
        let fonts = self.compact_fonts(source, &entries, limit)?;
        let family = *fonts.ids.first().ok_or_else(unsupported)?;
        let old = read(
            source,
            stream_id(&entries, VIEW)?.ok_or_else(unsupported)?,
            limit,
        )?;
        let view = if let Some(policy) = super::running::compact_policy(setup, &old, 0xffff) {
            policy.view(setup, family)?
        } else {
            setup.view(None, family)?
        };
        self.rewrite_related(
            source,
            &[
                (VIEW.to_owned(), view),
                (FONT_STREAM_PATH.to_owned(), fonts.after),
            ],
            limit,
        )?
        .ok_or_else(unsupported)
    }

    /// Return a copy with modern paper size, margins and direction updated.
    /// A separate section or PageLayoutStyle takes precedence and is not
    /// safe to replace by changing the view defaults alone.
    pub fn prepare_original_page_setup(
        &self,
        settings: JtdPageSetup,
        limit: usize,
    ) -> Result<Vec<u8>> {
        let source = self.writable_source()?;
        let entries = source.directory_entries()?;
        if stream_id(&entries, PAGE_LAYOUT_STYLE_PATH)?.is_some()
            || self.section_source_candidate().is_some()
        {
            return Err(unsupported());
        }
        let before = stream_id(&entries, VIEW)?
            .map(|id| read(source, id, limit))
            .transpose()?;
        let mut streams = Vec::new();
        let family = if before.is_none() {
            // Initialize a fresh view with the editor's default Japanese
            // sans-serif family. An existing view owns its own font selection.
            let fonts = self.compact_fonts(source, &entries, limit)?;
            if fonts.before != fonts.after {
                streams.push((FONT_STREAM_PATH.to_owned(), fonts.after));
            }
            *fonts.ids.first().ok_or_else(unsupported)?
        } else {
            default_font_id(self).unwrap_or(0xffff)
        };
        let view = if let Some(old) = self.compact_page_setup()
            && let Some(policy) = before
                .as_deref()
                .and_then(|data| super::running::compact_policy(old, data, family))
        {
            policy.view(settings, family)?
        } else {
            settings.view(before.as_deref(), family)?
        };
        streams.push((VIEW.to_owned(), view));
        let copy = self.related_streams(&streams, limit)?;
        let checked = parse_document(&copy)?;
        let [w, h] = settings.size.map(u32::from);
        let mode = if settings.vertical {
            WritingMode::VerticalRl
        } else {
            WritingMode::Horizontal
        };
        if checked.page_size_mm100_candidate() != Some((w, h))
            || checked.page_margins_mm100_candidate() != Some(settings.margins)
            || checked.writing_mode_candidate() != Some(mode)
            || checked.plain_text() != self.plain_text()
        {
            return Err(Error::InvalidData(
                "JTD page setup did not round trip".into(),
            ));
        }
        Ok(copy)
    }
}

/// Exact identification of the writer's compact modern view. This does not
/// assert the provenance of any other stream in the file.
impl Document {
    pub fn compact_page_setup(&self) -> Option<JtdPageSetup> {
        let (w, h) = self.page_size_mm100_candidate()?;
        let setup = JtdPageSetup {
            size: [w.try_into().ok()?, h.try_into().ok()?],
            margins: self.page_margins_mm100_candidate()?,
            vertical: self.writing_mode_candidate()? == WritingMode::VerticalRl,
        };
        let view = self
            .unknown_styles()
            .iter()
            .find(|s| s.name() == Some(VIEW))?;
        let family = default_font_id(self)?;
        (setup.view(None, family).ok()?.as_slice() == view.payload()
            || super::running::compact_policy(setup, view.payload(), family).is_some())
        .then_some(setup)
    }
}
