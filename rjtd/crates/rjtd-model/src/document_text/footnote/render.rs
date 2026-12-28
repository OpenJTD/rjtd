use super::source::*;
use crate::*;

/// Output-only placement. The link binds the two texts, not a printed note
/// area. Reserve complete lines only on an otherwise plain page.
pub(crate) struct FootnoteBlock {
    note: DocumentFootnoteTextCandidate,
    rows: Vec<std::ops::Range<usize>>,
    line_height: f32,
    left: f32,
    right: f32,
    separator: f32,
    baseline: f32,
    font_size: f32,
}

// Preserve the one-line width budget, including its substitution allowance.
// A half-cell estimate for all Latin letters clips wide glyphs such as W.
fn note_cells(c: char) -> f64 {
    match c {
        ' ' | 'i' | 'l' | '.' | ',' | ':' => 0.5,
        '0'..='9' => 0.75,
        _ => 1.0,
    }
}

fn note_line_end(text: &str, mut remaining: f64) -> Option<usize> {
    let mut last_break = None;
    let mut last_space = None;
    let mut previous = None;
    for (index, c) in text.char_indices() {
        if index > 0
            && !is_text_continuation(c)
            && !matches!(
                c,
                '\u{200d}' | '\u{1f3fb}'..='\u{1f3ff}' | '、' | '。' | '」' | '』' | '）'
            )
            && !matches!(previous, Some('\u{200d}' | '「' | '『' | '（'))
        {
            last_break = Some(index);
            if previous == Some(' ') {
                last_space = Some(index);
            }
        }
        remaining -= note_cells(c);
        if remaining < 0.0 {
            return last_space.or(last_break);
        }
        previous = Some(c);
    }
    Some(text.len())
}

impl FootnoteBlock {
    pub(crate) fn for_page(
        core: &DocumentCore,
        layout: PageLayout,
        page: usize,
        lines: &[PageTextLine],
    ) -> Option<Self> {
        let measured = lines
            .first()
            .is_some_and(|line| line.compact_format.is_some());
        if (!measured && (page != 1 || core.page_count() != 1)) || core.writing_mode.is_vertical() {
            return None;
        }
        let doc = core.document();
        let note = linked_footnote_text(doc)?;
        if !measured
            && (!doc.table_candidates().is_empty()
                || !doc.object_frame_records().is_empty()
                || !doc.object_stream_candidates().is_empty()
                || !doc.page_marks().is_empty()
                || doc.raw_streams().iter().any(|s| s.name() == "/LineMark")
                || fallback_text_origin(layout, doc).is_some()
                || core.page_box_text(layout, page).is_some()
                || core.page_decoration(0).is_some()
                || native_running_text(doc, layout, core.writing_mode, page).is_some())
        {
            return None;
        }
        let marker = native_visible_text_span(doc, note.marker(), note.body_marker_span())?;
        // A cached reference must still occur exactly once on the live page.
        let mut matches = lines
            .iter()
            .flat_map(|line| page_text_line_fragments(doc, line))
            .filter(|f| f.source_span.as_ref() == Some(&marker) && f.text == note.marker());
        matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        let default_font = document_default_font_size_px(doc);
        let font_size = default_font.unwrap_or(APP_FONT_SIZE_PX) * if measured { 0.72 } else { 1. };
        let line_height = APP_LINE_HEIGHT_PX.max(font_size * 1.6);
        if note
            .marker()
            .chars()
            .chain(note.text().chars())
            .any(char::is_control)
        {
            return None;
        }
        let width = f64::from(layout.body_width_px()) / (1.1 * f64::from(font_size));
        let mut available =
            width - note.marker().chars().map(note_cells).sum::<f64>() - note_cells(' ');
        let body_limit = if measured {
            lines.last()?.native_line_top(doc, layout, page)? + line_height
        } else {
            layout.margin_top_px() + (lines.len() + 1) as f32 * line_height
        };
        let mut separator = layout.height_px() - layout.margin_bottom_px();
        let mut rows = Vec::new();
        let mut start = 0;
        while start < note.text().len() {
            separator -= line_height;
            if separator < body_limit {
                return None; // Never paint a partial note over the body.
            }
            let end = start + note_line_end(&note.text()[start..], available)?;
            rows.push(start..end);
            start = end;
            available = width;
        }
        // A large inline font can extend below the normal row even when
        // the line count fits. Keep one clear row before the separator.
        if let Some(resolver) = document_text_style_resolver(doc) {
            for (index, line) in lines.iter().enumerate() {
                let fragments = page_text_line_style_fragments(doc, line, Some(&resolver));
                let size = text_line_font_size(Some(&resolver), &fragments, default_font);
                let top = if measured {
                    line.native_line_top(doc, layout, page)?
                } else {
                    layout.margin_top_px() + index as f32 * line_height
                };
                if top + size * 1.6 + line_height > separator {
                    return None;
                }
            }
        }
        Some(Self {
            note,
            rows,
            line_height,
            left: layout.margin_left_px(),
            right: layout.width_px() - layout.margin_right_px(),
            separator,
            baseline: separator + font_size,
            font_size,
        })
    }

    pub(crate) fn push_svg(&self, svg: &mut String, family: &str) {
        svg.push_str(&format!(
            r##"<g class="rjtd-footnote" data-source="/Footnote" data-fallback="true" data-decoded="false" data-geometry-decoded="false"><line x1="{:.3}" y1="{:.3}" x2="{:.3}" y2="{:.3}" stroke="#111111" stroke-width="0.8"/>"##,
            self.left, self.separator, self.right, self.separator
        ));
        for (index, range) in self.rows.iter().enumerate() {
            let y = self.baseline + self.line_height * index as f32;
            svg.push_str(&format!(
                r##"<text x="{:.3}" y="{y:.3}" font-size="{:.3}" font-family="{}" fill="#111111" xml:space="preserve">"##,
                self.left, self.font_size, escape_xml(family)
            ));
            if index == 0 {
                svg.push_str(&escape_xml(self.note.marker()));
                svg.push(' ');
            }
            svg.push_str(&escape_xml(&self.note.text()[range.clone()]));
            svg.push_str("</text>");
        }
        svg.push_str("</g>");
    }

    pub(crate) fn push_layer_json(&self, output: &mut String, family: &str) {
        let span = self.note.source_span();
        output.push_str(&format!(
            r#",{{"type":"footnoteTextCandidate","sourceStream":"/Footnote","jtdByteRange":{{"start":{},"end":{}}},"marker":{},"text":{},"x":{:.3},"baseline":{:.3},"fontSize":{:.3},"fontFamily":{},"separator":{{"x1":{:.3},"x2":{:.3},"y":{:.3}}},"fallback":true,"decoded":false,"geometryDecoded":false,"placementDecoded":false"#,
            span.byte_start(), span.byte_end(), json_string(self.note.marker()), json_string(self.note.text()),
            self.left, self.baseline, self.font_size, json_string(family), self.left, self.right, self.separator
        ));
        if self.rows.len() > 1 {
            // Exclusive scalar offsets in "text"; the marker is separate.
            let mut end = 0;
            let ends: Vec<usize> = self
                .rows
                .iter()
                .map(|r| {
                    end += self.note.text()[r.clone()].chars().count();
                    end
                })
                .collect();
            output.push_str(&format!(
                r#","lineHeight":{:.3},"lineEndChars":{ends:?}"#,
                self.line_height
            ));
        }
        output.push('}');
    }
}

/// Literal paragraph rows in the corroborated no-layout-mark note profile.
/// The known 600 line-gap profile retains a 60% gap; general units stay unproven.
pub(crate) fn linked_footnote_body_line_top(
    document: &Document,
    layout: PageLayout,
    page: usize,
    line: &PageTextLine,
) -> Option<f32> {
    if page != 1
        || !layout.has_source_margins()
        || !document.page_marks().is_empty()
        || document
            .raw_streams()
            .iter()
            .any(|s| s.name() == "/LineMark")
        || document
            .unknown_styles()
            .iter()
            .any(|s| s.name() == Some(PAGE_LAYOUT_STYLE_PATH))
        || !document.table_candidates().is_empty()
        || !document.object_frame_records().is_empty()
        || !document.object_stream_candidates().is_empty()
        || document.english_justification_candidate() != Some(true)
    {
        return None;
    }
    let note = linked_footnote_text(document)?;
    let resolver = document_text_style_resolver(document)?;
    let span = native_visible_text_span(document, note.marker(), note.body_marker_span())?;
    linked_footnote_marker_script_basis(document, &resolver, &span)?;
    let font = document_default_font_size_px(document)?;
    if (font - hundredth_millimeters_to_css_px(370)).abs() > 0.01 {
        return None;
    }
    let flow = document.document_text_flow()?;
    if [2, 3, 4, 5].into_iter().any(|id| {
        resolver.uniform_optional_value_in_range(
            flow.source_span().unit_start(),
            flow.source_span().unit_end(),
            id,
        ) != Some(None)
    }) {
        return None;
    }
    let mut paragraphs = Vec::new();
    for block in document.blocks() {
        let Block::Paragraph(paragraph) = block else {
            return None;
        };
        if paragraph
            .inlines()
            .iter()
            .any(|inline| matches!(inline, Inline::Unknown(_)))
        {
            return None;
        }
        let text = paragraph_text(paragraph);
        if text.is_empty()
            || text.contains(['\n', '\r'])
            || text_width_px_for_font_size(font, &text) as f32
                > layout.width_px() - layout.margin_left_px() - layout.margin_right_px()
        {
            return None;
        }
        paragraphs.push(text);
    }
    if paragraphs.len() != 2 {
        return None;
    }
    let literal = flow
        .events()
        .iter()
        .filter(|event| {
            event.kind() == DocumentTextFlowKind::Text
                || (event.kind() == DocumentTextFlowKind::Inline
                    && matches!(event.selector(), Some(1 | 3)))
        })
        .map(|e| e.text())
        .collect::<String>();
    if literal != paragraphs.join("\n")
        || flow.events().iter().any(|event| {
            (event.kind() == DocumentTextFlowKind::Control && event.code() == Some(12))
                || (event.kind() == DocumentTextFlowKind::Record
                    && !note_record(event, 0x10, 0)
                    && event.raw_words() != [0x1c, 0, 12, 0, 5, 0, 517, 512, 12, 0, 0, 0x1f])
        })
    {
        return None;
    }
    let index = line.paragraph_index()?;
    if line.char_start() != 0 || line.text() != paragraphs.get(index)? {
        return None;
    }
    let top = layout.margin_top_px() + index as f32 * font * 1.6;
    (top + font * 1.6 <= layout.height_px() - layout.margin_bottom_px()).then_some(top)
}
