use crate::{Document, TextSourceSpan};
use rjtd_core::document_text::{DocumentTextStyleResolver, DocumentTextStyleTypedValue};
use rjtd_core::style_stream::{
    DOCUMENT_VIEW_STYLES_PATH, StyleStreamRecordLayout, summarize_style_stream,
};

pub(crate) fn document_text_style_resolver(
    document: &Document,
) -> Option<DocumentTextStyleResolver> {
    let bytes = document
        .raw_streams()
        .iter()
        .find(|stream| stream.name() == "/DocumentText")?
        .bytes();
    if !bytes.starts_with(b"SsmgV.01") {
        return None;
    }
    if bytes.get(20..28) != Some(b"TextV.01".as_slice()) {
        return DocumentTextStyleResolver::from_qlst_bytes(bytes);
    }
    Some(DocumentTextStyleResolver::from_document_text_bytes(bytes))
}

// Only these two payloads have a corroborated 600 gap profile. Keep the
// observed pitch association separate from the English justification switch.
struct BodySpacing {
    english_justification: bool,
}

impl Document {
    /// Controlled 60% spacing association; a general binary-unit formula is unproven.
    pub fn character_spacing_percent_candidate(&self) -> Option<u16> {
        let font = document_view_style_payload(self, 0x1006)?;
        (matches!(font.len(), 20 | 21)
            && font.get(..3) == Some(&[0x1f, 0, 0])
            && font.get(16..18) == Some(&[2, 0x66])
            && document_view_style_payload(self, 0x100b)? == [2, 0, 13, 0, 4, 0, 0, 0, 8])
        .then_some(60)
    }
    /// Bounded western-style candidate; unknown records remain in unknown_styles.
    /// Absence of the optional off value is enabled only in this observed profile.
    pub fn english_justification_candidate(&self) -> Option<bool> {
        Some(self.body_spacing_600()?.english_justification)
    }

    #[cfg(feature = "rendering")]
    pub(crate) fn body_pitch_candidate_px(&self, font: f32) -> Option<f32> {
        self.body_spacing_600().map(|_| font * 1.6)
    }

    fn body_spacing_600(&self) -> Option<BodySpacing> {
        let english_justification = match document_view_style_payload(self, 0x100b)? {
            [2, 2, 0x58, 0, 4, 0, 0, 0, 8] => true,
            [2, 2, 0x58, 0x40, 0, 4, 0, 0, 0, 8] => false,
            _ => return None,
        };
        Some(BodySpacing {
            english_justification,
        })
    }
}

pub(crate) fn document_view_style_payload(document: &Document, code: u16) -> Option<&[u8]> {
    let styles = document
        .unknown_styles()
        .iter()
        .filter(|style| style.name() == Some(DOCUMENT_VIEW_STYLES_PATH))
        .collect::<Vec<_>>();
    let [style] = styles.as_slice() else {
        return None;
    };
    let bytes = style.payload();
    let summary = summarize_style_stream(bytes);
    if summary.record_layout() != StyleStreamRecordLayout::Sequential {
        return None;
    }
    let records = summary
        .records()
        .iter()
        .filter(|record| record.code() == code)
        .collect::<Vec<_>>();
    let [record] = records.as_slice() else {
        return None;
    };
    let start = record.offset().checked_add(4)?;
    bytes.get(start..start.checked_add(record.payload_len())?)
}

pub(crate) fn document_default_font_size_mm100(document: &Document) -> Option<u16> {
    let payload = document_view_style_payload(document, 0x1006)?;
    if !matches!(payload.len(), 20 | 21) {
        return None;
    }
    if payload.get(..3) != Some(&[0x1f, 0, 0]) {
        return None;
    }
    valid_font_size_mm100(u16::from_be_bytes([payload[3], payload[4]]))
}

fn valid_font_size_mm100(size_mm100: u16) -> Option<u16> {
    if matches!(size_mm100, 0 | 0xfffd..=0xffff) {
        return None;
    }
    Some(size_mm100)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFontSize {
    Default,
    Mm100(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceCharacterStyle<'a> {
    pub(super) flags: Option<u32>,
    pub(super) underline: bool,
    pub(super) script: Option<&'static str>,
    pub(super) script_basis: Option<&'static str>,
    pub(super) font: Option<(u16, &'a str)>,
}

pub(crate) fn document_text_source_font_size(
    resolver: &DocumentTextStyleResolver,
    source_span: &TextSourceSpan,
) -> Option<SourceFontSize> {
    let value = resolver.uniform_optional_value_in_range(
        source_span.unit_start(),
        source_span.unit_end(),
        2,
    )?;
    match value {
        Some(DocumentTextStyleTypedValue::U16(0)) | None => Some(SourceFontSize::Default),
        Some(DocumentTextStyleTypedValue::U16(size_mm100)) => {
            Some(SourceFontSize::Mm100(valid_font_size_mm100(size_mm100)?))
        }
        _ => None,
    }
}

pub(crate) fn default_font_id(document: &Document) -> Option<u16> {
    let payload = document_view_style_payload(document, 0x1006)?;
    if !matches!(payload.len(), 20 | 21) || payload.get(..3) != Some(&[0x1f, 0, 0]) {
        return None;
    }
    Some(u16::from_be_bytes([payload[5], payload[6]]))
}

impl Document {
    pub(crate) fn source_font(&self, id: u16) -> Option<&crate::DocumentFont> {
        let mut fonts = self
            .fonts()
            .iter()
            .filter(|font| font.source_stream() == "/Font" && font.id() == id);
        let font = fonts.next()?;
        (fonts.next().is_none() && !font.name().trim().is_empty()).then_some(font)
    }
}

pub(super) fn document_text_source_character_style<'a>(
    document: &'a Document,
    resolver: &DocumentTextStyleResolver,
    span: &TextSourceSpan,
) -> SourceCharacterStyle<'a> {
    resolved_characters(
        document,
        resolver,
        span,
        || default_font_id(document),
        |id| Some(document.source_font(id)?.name()),
    )
}

fn resolved_characters<'a>(
    document: &'a Document,
    resolver: &DocumentTextStyleResolver,
    span: &TextSourceSpan,
    default_font: impl FnOnce() -> Option<u16>,
    family: impl FnOnce(u16) -> Option<&'a str>,
) -> SourceCharacterStyle<'a> {
    let value = |property| {
        resolver.uniform_optional_value_in_range(span.unit_start(), span.unit_end(), property)
    };
    let flags = match value(20) {
        Some(Some(DocumentTextStyleTypedValue::U32(flags)))
            if rjtd_core::document_text::JtdFace::known_flags(flags) =>
        {
            Some(flags)
        }
        _ => None,
    };
    let half_size = value(4) == Some(Some(DocumentTextStyleTypedValue::U8(50)))
        && value(5) == Some(Some(DocumentTextStyleTypedValue::U8(50)));
    let script = match (flags.map(|v| v & 0xc00), half_size) {
        (Some(0x0c00), true) => Some("super"),
        (Some(0x0400), true) => Some("sub"),
        _ => None,
    };
    let script_basis = if script.is_none()
        && flags == Some(0x8000_0000)
        && value(1) == Some(Some(DocumentTextStyleTypedValue::U16(1)))
    {
        crate::linked_footnote_marker_script_basis(document, resolver, span)
    } else {
        None
    };
    let script = script.or(script_basis.map(|_| "super"));
    let font_id = match value(3) {
        Some(Some(DocumentTextStyleTypedValue::U16(0xffff))) | Some(None) => default_font(),
        Some(Some(DocumentTextStyleTypedValue::U16(id))) if id < 0xfffd => Some(id),
        _ => None,
    };
    let font = font_id.and_then(|id| Some((id, family(id)?)));
    SourceCharacterStyle {
        flags,
        underline: flags.is_some_and(|f| f & 0x10 != 0)
            && value(13) == Some(Some(DocumentTextStyleTypedValue::U16(1))),
        script,
        script_basis,
        font,
    }
}

pub(super) fn document_text_packed_bgr(
    resolver: &DocumentTextStyleResolver,
    source_span: &TextSourceSpan,
) -> Option<u32> {
    let DocumentTextStyleTypedValue::U32(bgr) =
        resolver.uniform_value_in_range(source_span.unit_start(), source_span.unit_end(), 15)?
    else {
        return None;
    };
    // Native black/red/blue and existing green/navy probes agree on BGR24.
    // Automatic-color and unknown high-byte states keep the renderer fallback.
    if bgr & 0xff00_0000 != 0 {
        return None;
    }
    Some(bgr)
}

fn document_text_style_resolver_for_span(
    document: &Document,
    span: &TextSourceSpan,
) -> Option<DocumentTextStyleResolver> {
    if span.unit_start() >= span.unit_end()
        || span.unit_start().checked_mul(2)? != span.byte_start()
        || span.unit_end().checked_mul(2)? != span.byte_end()
    {
        return None;
    }
    let mut streams = document
        .raw_streams()
        .iter()
        .filter(|stream| stream.name() == "/DocumentText");
    let bytes = streams.next()?.bytes();
    if streams.next().is_some() {
        return None;
    }
    let count = usize::try_from(u32::from_be_bytes(bytes.get(28..32)?.try_into().ok()?)).ok()?;
    if span.unit_start() < 16
        || span.unit_end() > 16_usize.checked_add(count)?
        || 32_usize.checked_add(count.checked_mul(2)?)? > bytes.len()
    {
        return None;
    }
    document_text_style_resolver(document)
}

impl Document {
    /// Resolved family names for named TextV.01 content in physical UTF-16
    /// coordinates. Gaps are unresolved. Parse the style section only once
    /// so a long paragraph can keep its interior font changes.
    pub fn text_font_runs(&self) -> Vec<(std::ops::Range<usize>, &str)> {
        use rjtd_core::document_text::{DocumentTextStyleEvent, parse_document_text_style_section};
        let mut streams = self
            .raw_streams()
            .iter()
            .filter(|s| s.name() == "/DocumentText");
        let Some(stream) = streams.next() else {
            return Vec::new();
        };
        let raw = stream.bytes();
        if streams.next().is_some()
            || !raw.starts_with(b"SsmgV.01")
            || raw.get(20..28) != Some(b"TextV.01")
        {
            return Vec::new();
        }
        let section = parse_document_text_style_section(raw);
        if section.truncated() {
            return Vec::new();
        }
        let mut families = std::collections::BTreeMap::new();
        for font in self
            .fonts()
            .iter()
            .filter(|f| f.source_stream() == "/Font" && f.id() < 0xfffd)
        {
            families
                .entry(font.id())
                .and_modify(|v| *v = None)
                .or_insert_with(|| (!font.name().trim().is_empty()).then_some(font.name()));
        }
        let default = default_font_id(self);
        let mut current = default;
        let mut runs = Vec::new();
        let mut start = 16;
        for event in section.events() {
            let DocumentTextStyleEvent::PropertyChange(change) = event else {
                continue;
            };
            for property in change.properties().iter().filter(|p| p.property_id() == 3) {
                let id = match property.typed_value() {
                    Some(DocumentTextStyleTypedValue::U16(0xffff)) => default,
                    Some(DocumentTextStyleTypedValue::U16(id)) if id < 0xfffd => Some(id),
                    _ => None,
                };
                if id == current {
                    continue;
                }
                let end = change.source_span().unit_start();
                if start < end
                    && let Some(Some(family)) = current.and_then(|id| families.get(&id))
                {
                    runs.push((start..end, *family));
                }
                current = id;
                start = end;
            }
        }
        if let Some(last) = section.events().last() {
            let end = match last {
                DocumentTextStyleEvent::Run(r) => r.source_span().unit_end(),
                DocumentTextStyleEvent::PropertyChange(c) => c.source_span().unit_end(),
            };
            if start < end
                && let Some(Some(family)) = current.and_then(|id| families.get(&id))
            {
                runs.push((start..end, *family));
            }
        }
        runs
    }

    pub fn default_font_size_mm100_candidate(&self) -> Option<u16> {
        document_default_font_size_mm100(self)
    }
    pub fn text_font_size_source_candidate(&self, span: &TextSourceSpan) -> Option<SourceFontSize> {
        document_text_source_font_size(&document_text_style_resolver_for_span(self, span)?, span)
    }
    /// Uniform bounded source flags and raw font identity; never a CSS family list.
    pub fn text_character_style_source_candidate(
        &self,
        span: &TextSourceSpan,
    ) -> Option<SourceCharacterStyle<'_>> {
        Some(document_text_source_character_style(
            self,
            &document_text_style_resolver_for_span(self, span)?,
            span,
        ))
    }
    pub fn text_foreground_bgr24_candidate(&self, span: &TextSourceSpan) -> Option<u32> {
        document_text_packed_bgr(&document_text_style_resolver_for_span(self, span)?, span)
    }
}
impl SourceCharacterStyle<'_> {
    pub fn flags(&self) -> Option<u32> {
        self.flags
    }
    pub fn bold_candidate(&self) -> bool {
        self.flags.is_some_and(|v| v & 0x0400_0000 != 0)
    }
    pub fn italic_candidate(&self) -> bool {
        self.flags.is_some_and(|v| v & 0x1000_0000 != 0)
    }
    pub fn underline_candidate(&self) -> bool {
        self.underline
    }
    pub fn script_candidate(&self) -> Option<&'static str> {
        self.script
    }
    pub fn script_basis(&self) -> Option<&'static str> {
        self.script_basis
    }
    pub fn font(&self) -> Option<(u16, &str)> {
        self.font
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentStyleRun<'a> {
    pub units: std::ops::Range<usize>,
    pub style: SourceCharacterStyle<'a>,
    pub size: Option<SourceFontSize>,
    pub foreground_bgr: Option<u32>,
}

impl Document {
    /// Source-backed changes in physical UTF-16 units. Never extrapolate
    /// defaults across a gap in the style section.
    pub fn text_style_runs(&self) -> Vec<DocumentStyleRun<'_>> {
        let Some(resolver) = document_text_style_resolver(self).filter(|r| !r.truncated()) else {
            return vec![];
        };
        let default = default_font_id(self);
        let mut families = std::collections::BTreeMap::new();
        for font in self
            .fonts()
            .iter()
            .filter(|f| f.source_stream() == "/Font" && f.id() < 0xfffd)
        {
            families
                .entry(font.id())
                .and_modify(|v| *v = None)
                .or_insert_with(|| (!font.name().trim().is_empty()).then_some(font.name()));
        }
        let mut runs: Vec<DocumentStyleRun<'_>> = Vec::new();
        for units in resolver.source_ranges() {
            let span = TextSourceSpan::new(units.start * 2, units.end * 2, units.start, units.end);
            let style = resolved_characters(
                self,
                &resolver,
                &span,
                || default,
                |id| families.get(&id).copied().flatten(),
            );
            let size = document_text_source_font_size(&resolver, &span);
            let foreground_bgr = document_text_packed_bgr(&resolver, &span);
            if let Some(last) = runs.last_mut()
                && last.units.end == units.start
                && last.style == style
                && last.size == size
                && last.foreground_bgr == foreground_bgr
            {
                last.units.end = units.end;
            } else {
                runs.push(DocumentStyleRun {
                    units,
                    style,
                    size,
                    foreground_bgr,
                });
            }
        }
        runs
    }
}
