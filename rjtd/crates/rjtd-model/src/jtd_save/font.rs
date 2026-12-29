use super::*;
use rjtd_core::document_text::{
    DocumentTextStyleEvent, DocumentTextStyleTypedValue as Value, JtdCharacterEdit,
    parse_document_text_style_section, restyle_document_text_ranges,
};
use rjtd_core::font_stream::{FONT_STREAM_PATH, register_font_names};
use std::collections::BTreeSet;

/// A family name on one original, contiguous UTF-16 range. JTD keeps
/// a reference by name. No platform path or font program is stored.
#[derive(Debug, Clone, Copy)]
pub struct JtdFontEdit<'a> {
    pub unit_start: usize,
    pub expected: &'a str,
    pub family: &'a str,
}

/// A delta on one literal UTF-16 range. Unspecified properties are preserved.
/// Adjacent changes may use different sets of properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct JtdStyleEdit<'a> {
    pub unit_start: usize,
    pub expected: &'a str,
    pub family: Option<&'a str>,
    pub face: Option<crate::JtdFace>,
    pub size_mm100: Option<u16>,
    pub color: Option<crate::JtdColor>,
}

#[derive(Default)]
pub(super) struct Fonts {
    pub directory_id: Option<usize>,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
    pub ids: Vec<u16>,
}

impl Document {
    /// Apply sorted, disjoint font ranges atomically. A missing family is
    /// registered once in the verified FontV.01 profile, creating /Font if
    /// absent. Reuse the returned copy for subsequent edits.
    pub fn prepare_original_font_edits(
        &self,
        edits: &[JtdFontEdit<'_>],
        max_output_bytes: usize,
    ) -> Result<Vec<u8>> {
        self.rewrite_original(max_output_bytes, edits, |body, ids| {
            let styles = edits
                .iter()
                .zip(ids)
                .map(|(edit, &id)| JtdCharacterEdit {
                    unit_start: edit.unit_start,
                    expected: edit.expected,
                    style: JtdCharacterStyle::FontId(id),
                })
                .collect::<Vec<_>>();
            restyle_document_text_ranges(body, &styles, max_output_bytes)
        })
    }

    /// Register all new family names and apply the ranges in one checked copy.
    pub fn prepare_original_style_edits(
        &self,
        edits: &[JtdStyleEdit<'_>],
        max_output_bytes: usize,
    ) -> Result<Vec<u8>> {
        if edits.is_empty() || edits.len() > max_output_bytes / 2 {
            return Err(Error::Unsupported("invalid number of JTD style edits"));
        }
        let fonts = edits
            .iter()
            .filter_map(|e| {
                Some(JtdFontEdit {
                    unit_start: e.unit_start,
                    expected: e.expected,
                    family: e.family?,
                })
            })
            .collect::<Vec<_>>();
        self.rewrite_original(max_output_bytes, &fonts, |body, ids| {
            if ids.len() != fonts.len() || edits.len() > body.len() / 2 {
                return Err(Error::Unsupported("inconsistent JTD style ranges"));
            }
            let mut ids = ids.iter().copied();
            let styles = edits
                .iter()
                .map(|e| JtdCharacterEdit {
                    unit_start: e.unit_start,
                    expected: e.expected,
                    style: JtdCharacterStyle::Properties(crate::JtdCharacterProperties {
                        face: e.face,
                        size_mm100: e.size_mm100,
                        color: e.color,
                        font_id: e.family.and_then(|_| ids.next()),
                    }),
                })
                .collect::<Vec<_>>();
            restyle_document_text_ranges(body, &styles, max_output_bytes)
        })
    }

    pub(super) fn prepare_fonts(
        &self,
        source: &SourceContainer,
        entries: &[CfbDirectoryEntry],
        body: &[u8],
        edits: &[JtdFontEdit<'_>],
        limit: usize,
    ) -> Result<Fonts> {
        if edits.is_empty() {
            return Ok(Fonts::default());
        }
        if edits.len() > body.len() / 2 {
            return Err(Error::Unsupported("too many JTD font edits"));
        }
        let names = edits.iter().map(|e| e.family).collect::<Vec<_>>();
        self.register_families(source, entries, body, &names, limit)
    }

    pub(super) fn register_families(
        &self,
        source: &SourceContainer,
        entries: &[CfbDirectoryEntry],
        body: &[u8],
        names: &[&str],
        limit: usize,
    ) -> Result<Fonts> {
        let directory_id = stream_id(entries, FONT_STREAM_PATH)?;
        let original = directory_id.map(|id| read(source, id, limit)).transpose()?;
        // Don't accidentally bind an unresolved reference elsewhere in the document.
        let mut reserved = BTreeSet::new();
        if let Some(id) = crate::document_text_text_style::default_font_id(self) {
            reserved.insert(id);
        }
        for event in parse_document_text_style_section(body).events() {
            if let DocumentTextStyleEvent::PropertyChange(change) = event {
                for prop in change.properties().iter().filter(|p| p.property_id() == 3) {
                    let Some(Value::U16(id)) = prop.typed_value() else {
                        return Err(Error::Unsupported("unknown Font reference"));
                    };
                    reserved.insert(id);
                }
            }
        }
        let (after, ids) = register_font_names(original.as_deref(), names, &reserved, limit)?;
        Ok(Fonts {
            directory_id,
            before: original.unwrap_or_default(),
            after,
            ids,
        })
    }
}
