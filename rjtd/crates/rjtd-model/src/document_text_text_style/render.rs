use super::source::*;
use crate::{Document, TextSourceSpan, hundredth_millimeters_to_css_px};
use rjtd_core::document_text::DocumentTextStyleResolver;

pub(crate) const DOCUMENT_TEXT_PROPERTY_15_COLOR_BASIS: &str =
    "document-text-style-property-15-text-run-candidate";

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DocumentTextFontSize {
    pub(crate) px: f32,
    pub(crate) basis: &'static str,
}

pub(crate) fn document_default_font_size_px(document: &Document) -> Option<f32> {
    Some(hundredth_millimeters_to_css_px(u32::from(
        document_default_font_size_mm100(document)?,
    )))
}

pub(crate) fn document_text_font_size(
    resolver: &DocumentTextStyleResolver,
    source_span: &TextSourceSpan,
    default_font_size_px: Option<f32>,
) -> Option<DocumentTextFontSize> {
    match document_text_source_font_size(resolver, source_span)? {
        SourceFontSize::Default => Some(DocumentTextFontSize {
            px: default_font_size_px?,
            basis: "document-view-style-1006-default",
        }),
        SourceFontSize::Mm100(size) => Some(DocumentTextFontSize {
            px: hundredth_millimeters_to_css_px(u32::from(size)),
            basis: "document-text-style-property-2",
        }),
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct DocumentTextCharacterStyle {
    pub(crate) table_indent: usize,
    pub(crate) table_advance: Option<f32>,
    pub(crate) saved_run: Option<crate::SavedRun>,
    pub(crate) source_unit_start: Option<usize>,
    pub(crate) flags: Option<u32>,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    pub(crate) script: Option<&'static str>,
    pub(crate) script_basis: Option<&'static str>,
    pub(crate) font: Option<(u16, String)>,
}

impl DocumentTextCharacterStyle {
    pub(crate) fn apply_row_metrics(&mut self, run: Option<crate::SavedRun>, em: f32) {
        self.saved_run = run;
        if run.is_some() {
            self.table_advance = None;
        } else if let Some(width) = self.table_advance {
            self.table_indent = 0;
            self.saved_run = Some(crate::SavedRun {
                advance: width,
                width,
                pitch: Some(em * 0.5),
                spacing: None,
                scale: 1.,
                inset: 0.,
            });
        }
    }

    pub(crate) fn font_scale(&self) -> f32 {
        if self.script.is_some() { 0.5 } else { 1.0 }
    }

    pub(crate) fn baseline_shift(&self, unscaled_font_size: f32) -> f32 {
        // The controlled character-style print raises an explicit half-size
        // superscript by 4.80 pt at 10.44 pt. This is an em-relative fallback,
        // independent of the half-em rise observed for linked note markers.
        match (self.script, self.script_basis) {
            (Some("super"), None) => -unscaled_font_size * 0.46,
            (Some("super"), Some(_)) => -unscaled_font_size * 0.5,
            _ => 0.0,
        }
    }
}

/// A proportional substitute must fit the recorded half-width cells.
/// Restrict the estimate to a single fixed-pitch Japanese face and plain ASCII.
pub(crate) fn table_fixed_advance(
    document: &Document,
    resolver: &DocumentTextStyleResolver,
    span: &TextSourceSpan,
    text: &str,
    em: f32,
) -> Option<f32> {
    if text.is_empty() || !text.bytes().all(|c| c.is_ascii_graphic() || c == b' ') {
        return None;
    }
    let style = document_text_source_character_style(document, resolver, span);
    use rjtd_core::document_text::DocumentTextStyleTypedValue::U8;
    if style.script.is_some()
        || ![4, 5].into_iter().all(|key| {
            matches!(
                resolver.uniform_optional_value_in_range(span.unit_start(), span.unit_end(), key),
                Some(None | Some(U8(0 | 100)))
            )
        })
    {
        return None;
    }
    let face = document.source_font(style.font?.0)?.japanese_face()?;
    if face == crate::JapaneseFace::ProportionalGothic {
        return None;
    }
    Some(crate::JapaneseSpacing::new(face, 0)?.width(text, em))
}

// A fixed-pitch substitute cannot preserve the spacing of Latin text
// set in proportional Japanese Gothic.
fn latin_proportional_families(name: &str) -> Vec<String> {
    [
        name,
        "MS PGothic",
        "Helvetica Neue",
        "Arial",
        "Liberation Sans",
        "Hiragino Sans",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

fn substitute_families(document: &Document, name: &str, text: &str) -> Vec<String> {
    // Keep the requested proportional face first. For Japanese runs
    // prefer proportional Japanese substitutes before fixed-pitch MS
    // Gothic or a Korean substitute with narrow Japanese glyphs.
    let japanese_fallback = if crate::is_malgun_face(name)
        && text
            .chars()
            .any(|c| matches!(c,'\u{3041}'..='\u{30ff}'|'\u{4e00}'..='\u{9fff}'))
        && !text.chars().any(|c| matches!(c, '\u{ac00}'..='\u{d7a3}'))
    {
        document
            .fonts()
            .iter()
            .find(|face| face.japanese_face() == Some(crate::JapaneseFace::Gothic))
    } else {
        None
    };

    let mut names = Vec::new();
    if let Some(face) = japanese_fallback {
        names.push(name.to_owned());
        names.extend(
            crate::font_family_aliases(face.name())
                .into_iter()
                .map(str::to_owned),
        );
        names.push(face.name().to_owned());
    } else {
        crate::push_font_family_with_aliases(&mut names, name);
    }
    names
}

// Native tables use source ASCII spaces as half-cell indentation. Keep
// the visible text and cursor on the same origin under font substitution.
pub(crate) fn table_indent(text: &str) -> usize {
    if !text.bytes().all(|c| c.is_ascii_graphic() || c == b' ') {
        return 0;
    }
    leading_padding(text)
}

fn leading_padding(text: &str) -> usize {
    let n = text.bytes().take_while(|&c| c == b' ').count();
    if n >= 2 && n < text.len() { n } else { 0 }
}
pub(crate) fn indent_origins(x: f32, em: f32, n: usize) -> String {
    (0..=n)
        .map(|i| format!("{:.3}", x + i as f32 * em * 0.5))
        .collect::<Vec<_>>()
        .join(" ")
}
pub(crate) fn indent_positions(positions: &mut [f64], em: f32, n: usize) {
    if n == 0 || n >= positions.len() {
        return;
    }
    let step = f64::from(em) * 0.5;
    let shift = step * n as f64 - positions[n];
    for (i, x) in positions.iter_mut().enumerate() {
        if i < n {
            *x = i as f64 * step;
        } else {
            *x += shift;
        }
    }
}

/// A table has a fixed width. Request the stored face first, retaining the
/// document's original substitutes if that exact face is unavailable.
pub(crate) fn table_run_font(
    document: &Document,
    resolver: &DocumentTextStyleResolver,
    text: &str,
    span: &TextSourceSpan,
) -> Option<String> {
    let (id, name) = document_text_source_character_style(document, resolver, span).font?;
    let mut names = if document.source_font(id)?.japanese_face()
        == Some(crate::JapaneseFace::ProportionalGothic)
        && text.is_ascii()
    {
        latin_proportional_families(name)
    } else {
        substitute_families(document, name, text)
    };
    names.dedup();
    Some(
        names
            .iter()
            .map(|n| crate::css_font_family_name(n))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

pub(crate) fn table_font_stack<'a>(
    preferred: Option<&str>,
    fallback: &'a str,
) -> std::borrow::Cow<'a, str> {
    match preferred {
        Some(name) if !fallback.starts_with(name) => format!("{name}, {fallback}").into(),
        _ => fallback.into(),
    }
}

pub(crate) fn document_text_character_style(
    document: &Document,
    resolver: &DocumentTextStyleResolver,
    span: &TextSourceSpan,
) -> DocumentTextCharacterStyle {
    character_style_for_run(document, resolver, span, None, "", false)
}

impl crate::PageTextLine {
    pub(crate) fn paint_character_style(
        &self,
        document: &Document,
        resolver: &DocumentTextStyleResolver,
        span: &TextSourceSpan,
        text: &str,
        table: &crate::PageTableProjection<'_>,
        em: f32,
    ) -> DocumentTextCharacterStyle {
        let mut style = character_style_for_run(
            document,
            resolver,
            span,
            self.recorded_slot,
            text,
            table.has_rule_layout(),
        );
        // A substitute font can widen the visible part of an indented
        // paragraph even when its leading spaces have the right pitch.
        if style.table_indent > 0 && self.recorded_column.is_none() && self.compact_format.is_none()
        {
            style.table_advance = table_fixed_advance(document, resolver, span, text, em);
        }
        // Empty table rows can also separate mixed Japanese paragraphs.
        // The leading ASCII padding retains its half-cell origins.
        if table.unpainted_rows
            && self.native_line_mark_index.is_some()
            && style.script.is_none()
            && !text.is_ascii()
            && crate::native_rule_text_supported(text)
        {
            style.table_indent = leading_padding(text);
        }
        style
    }
}

fn character_style_for_run(
    document: &Document,
    resolver: &DocumentTextStyleResolver,
    span: &TextSourceSpan,
    run: Option<crate::RecordedSlot>,
    text: &str,
    table: bool,
) -> DocumentTextCharacterStyle {
    let source = document_text_source_character_style(document, resolver, span);
    let inherited = run
        .and_then(|s| s.inherited_face())
        .and_then(|id| Some((id, document.source_font(id)?.name())));
    let font = inherited.or(source.font).map(|(id, name)| {
        let mut names = Vec::new();
        if let Some(face) = document
            .source_font(id)
            .and_then(crate::DocumentFont::japanese_face)
        {
            if table && face == crate::JapaneseFace::ProportionalGothic && text.is_ascii() {
                names = latin_proportional_families(name);
            } else {
                face.push_families(&mut names, name);
            }
            // Keep the actual saved face first. The extra-bold substitute
            // has proportional digits. Use it only for full-cell runs, so
            // a wider glyph cannot cover the following half-cell origin.
            if face == crate::JapaneseFace::Gothic
                && name.contains("特太ゴシック")
                && run.is_some()
                && crate::JapaneseSpacing::supports(text)
                && text
                    .chars()
                    .all(|c| crate::JapaneseSpacing::half_cells(c) == 2)
            {
                names.insert(1, "Hiragino Kaku Gothic StdN".into());
            }
        } else if run.is_none() {
            names = substitute_families(document, name, text);
        } else {
            crate::push_font_family_with_aliases(&mut names, name);
        }
        (id, crate::font_family_css_with_preferred(document, names))
    });
    DocumentTextCharacterStyle {
        table_indent: if table && run.is_none() && source.script.is_none() {
            table_indent(text)
        } else {
            0
        },
        table_advance: None,
        saved_run: None,
        source_unit_start: Some(span.unit_start()),
        flags: source.flags,
        bold: source.bold_candidate(),
        italic: source.italic_candidate(),
        underline: source.underline,
        script: source.script,
        script_basis: source.script_basis,
        font,
    }
}

pub(crate) fn document_text_foreground_color(
    resolver: &DocumentTextStyleResolver,
    source_span: &TextSourceSpan,
) -> Option<String> {
    let bgr = document_text_packed_bgr(resolver, source_span)?;
    Some(format!(
        "#{:02x}{:02x}{:02x}",
        bgr & 0xff,
        (bgr >> 8) & 0xff,
        (bgr >> 16) & 0xff
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DocumentTextProperty15ColorCandidate {
    pub(crate) packed_bgr: u32,
    pub(crate) css_color: &'static str,
}

pub(crate) fn document_text_property_15_color_candidate(
    resolver: &DocumentTextStyleResolver,
    source_span: &TextSourceSpan,
) -> Option<DocumentTextProperty15ColorCandidate> {
    let packed_bgr = document_text_packed_bgr(resolver, source_span)?;
    let css_color = packed_bgr_css_color(packed_bgr)?;
    Some(DocumentTextProperty15ColorCandidate {
        packed_bgr,
        css_color,
    })
}

fn packed_bgr_css_color(packed_bgr: u32) -> Option<&'static str> {
    match packed_bgr {
        0x0000_8000 => Some("#008000"),
        0x0066_0000 => Some("#000066"),
        0x0080_0000 => Some("#000080"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_table_paragraph_includes_padding_once_and_defers_to_row_metrics() {
        let mut style = DocumentTextCharacterStyle {
            table_indent: 2,
            table_advance: Some(24.),
            ..Default::default()
        };
        let mut measured = style.clone();
        style.apply_row_metrics(None, 12.);
        let run = style.saved_run.unwrap();
        assert_eq!(style.table_indent, 0);
        assert_eq!(run.positions("  AB", 12.), [0., 6., 12., 18., 24.]);
        assert_eq!(run.advance, run.width);
        let original = crate::SavedRun {
            advance: 32.,
            width: 32.,
            pitch: Some(8.),
            ..run
        };
        measured.apply_row_metrics(Some(original), 12.);
        assert_eq!(measured.table_advance, None);
        assert_eq!(measured.saved_run, Some(original));
    }

    #[test]
    fn table_origins_preserve_indentation_and_cursor_extent() {
        let n = table_indent("   ABC");
        assert_eq!(indent_origins(4., 12., n), "4.000 10.000 16.000 22.000");
        let mut positions = [0., 7., 14., 21., 29., 37., 45.];
        indent_positions(&mut positions, 12., n);
        assert_eq!(positions, [0., 6., 12., 18., 26., 34., 42.]);
        for text in [" A", "  ", "  A\tB", "  あ", "A   B"] {
            assert_eq!(table_indent(text), 0);
        }
    }

    #[test]
    fn latin_proportional_fallback_never_prefers_fixed_ms_gothic() {
        let names = latin_proportional_families("ＭＳ Ｐゴシック");
        assert_eq!(names[..2], ["ＭＳ Ｐゴシック", "MS PGothic"]);
        assert!(!names.iter().any(|name| name == "MS Gothic"));
    }
}
