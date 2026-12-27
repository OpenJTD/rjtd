use crate::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum VerticalPlacement {
    Flow,
    Tatechuyoko,
    SmallKana,
    Stop,
}

impl VerticalPlacement {
    // A vertical SVG run can turn these sideways. Keep the source characters
    // selectable in a single upright cell. Brackets and the prolonged sound
    // mark still need the ordinary vertical rotation.
    fn for_char(c: char) -> Self {
        match c {
            '、' | '。' => Self::Stop,
            'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'っ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ' | 'ゕ' | 'ゖ'
            | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ッ' | 'ャ' | 'ュ' | 'ョ' | 'ヮ' | 'ヵ' | 'ヶ' => {
                Self::SmallKana
            }
            _ => Self::Flow,
        }
    }

    fn mode(self) -> &'static str {
        if self == Self::Flow {
            "vertical-rl"
        } else {
            "horizontal-tb"
        }
    }

    fn extends_run(self, first: char, next: char) -> bool {
        self == Self::Tatechuyoko
            || is_text_continuation(next)
            || (self == Self::Flow
                && first.is_ascii() == next.is_ascii()
                && Self::for_char(next) == Self::Flow)
    }

    fn anchor(self) -> &'static str {
        if self == Self::Flow {
            "start"
        } else {
            "middle"
        }
    }
}

pub(crate) struct NativeVerticalRun {
    fragment: PageLayerTextFragment,
    column: f32,
    top: f32,
    font_size: f32,
    advance: f32,
    spacing: f32,
    placement: VerticalPlacement,
    record: usize,
}

impl NativeVerticalRun {
    // Relative to the cell's top centre. Upright punctuation uses the
    // lower-left ink of a horizontal glyph in the upper right of the cell.
    // These paint offsets do not move subsequent cells or the selection box.
    fn origin(&self) -> (f32, f32) {
        let (dx, dy) = match self.placement {
            VerticalPlacement::Flow => (0.0, 0.0),
            VerticalPlacement::Tatechuyoko => (0.0, 1.0),
            VerticalPlacement::SmallKana => (0.05, 0.8),
            VerticalPlacement::Stop => (0.6, 0.24),
        };
        (
            self.column + dx * self.font_size,
            self.top + dy * self.font_size,
        )
    }
}

/// Physical source columns and the controlled 60% character-spacing profile.
/// The percent association is a candidate, not a general binary-unit decoder.
pub(crate) fn native_vertical_projection(
    document: &Document,
    layout: PageLayout,
    page_number: usize,
    lines: &[PageTextLine],
    writing_mode: WritingMode,
) -> Option<Vec<NativeVerticalRun>> {
    if !writing_mode.is_vertical()
        || modern_source_writing_mode(document) != Some(WritingMode::VerticalRl)
        || !layout.has_source_margins()
    {
        return None;
    }
    let view = document
        .unknown_styles()
        .iter()
        .find(|s| s.name() == Some(DOCUMENT_VIEW_STYLES_PATH))?;
    let summary = summarize_style_stream(view.payload());
    let payload = |code| {
        let r = summary.records().iter().find(|r| r.code() == code)?;
        let at = r.offset().checked_add(4)?;
        view.payload().get(at..at.checked_add(r.payload_len())?)
    };
    let font = payload(0x1006)?;
    if document.character_spacing_percent_candidate() != Some(60) {
        return None;
    }
    let font_size = document_default_font_size_px(document)?;
    let default_font_id = u16::from_be_bytes(font.get(5..7)?.try_into().ok()?);
    let resolver = document_text_style_resolver(document)?;
    let candidates = document.tatechuyoko_candidates();
    let mut output = Vec::new();
    for line in lines {
        let record = line.native_line_mark_index?;
        let (page, top, _) = native_rule_line_placement(document, layout, record)?;
        if page != page_number {
            return None;
        }
        let column = layout.width_px()
            - layout.margin_right_px()
            - font_size / 2.0
            - (top - layout.margin_top_px());
        let mut y = layout.margin_top_px();
        for fragment in page_text_line_style_fragments(document, line, Some(&resolver)) {
            if fragment.text.is_empty() {
                continue;
            }
            let span =
                native_visible_text_span(document, &fragment.text, fragment.source_span.as_ref()?)?;
            if fragment.ruby_annotation.is_some()
                || (document_text_font_size(&resolver, &span, Some(font_size))?.px - font_size)
                    .abs()
                    > 0.01
            {
                return None;
            }
            let style = document_text_character_style(document, &resolver, &span);
            if style.bold
                || style.italic
                || style.underline
                || style.script.is_some()
                || style
                    .font
                    .as_ref()
                    .is_some_and(|(id, _)| *id != default_font_id)
            {
                return None;
            }
            if document_text_foreground_color(&resolver, &span)
                .is_some_and(|color| color != "#000000")
            {
                return None;
            }
            let tate = candidates.iter().find(|c| c.value_span() == &span);
            if candidates.iter().any(|c| {
                c.value_span().unit_start() < span.unit_end()
                    && span.unit_start() < c.value_span().unit_end()
            }) && tate.is_none()
            {
                return None;
            }
            let mut chars = fragment.text.char_indices().peekable();
            let mut char_start = fragment.char_start;
            let mut units_start = 0;
            while let Some((start, first)) = chars.next() {
                let placement = if tate.is_some() {
                    VerticalPlacement::Tatechuyoko
                } else {
                    VerticalPlacement::for_char(first)
                };
                while chars
                    .next_if(|&(_, c)| placement.extends_run(first, c))
                    .is_some()
                {}
                let end = chars.peek().map_or(fragment.text.len(), |&(i, _)| i);
                let text = &fragment.text[start..end];
                let char_end = char_start + text.chars().count();
                let units_end = units_start + text.encode_utf16().count();
                let (advance, spacing) = if placement != VerticalPlacement::Flow {
                    (font_size * 1.6, 0.0)
                } else if first.is_ascii() {
                    (text_width_px_for_font_size(font_size, text) as f32, 0.0)
                } else {
                    let cells = 1 + text
                        .chars()
                        .skip(1)
                        .filter(|&c| !is_text_continuation(c))
                        .count();
                    let spacing = font_size * 0.6;
                    (cells as f32 * (font_size + spacing), spacing)
                };
                output.push(NativeVerticalRun {
                    fragment: PageLayerTextFragment {
                        text: text.to_owned(),
                        paragraph_index: fragment.paragraph_index,
                        char_start,
                        char_end,
                        source_span: Some(span.subspan_by_units(units_start, units_end)),
                        ruby_annotation: None,
                    },
                    column,
                    top: y,
                    font_size,
                    advance,
                    spacing,
                    placement,
                    record,
                });
                char_start = char_end;
                units_start = units_end;
                y += advance;
            }
        }
        if y > layout.height_px() - layout.margin_bottom_px() + font_size {
            return None;
        }
    }
    Some(output)
}

pub(crate) fn push_native_vertical_svg(
    svg: &mut String,
    runs: &[NativeVerticalRun],
    font_family: &str,
) {
    for run in runs {
        let mode = run.placement.mode();
        let anchor = run.placement.anchor();
        let (x, y) = run.origin();
        svg.push_str(&format!("<text class=\"rjtd-native-vertical-text\" data-source=\"DocumentViewStyles+LineMark+PageMark\" data-line-mark-record-index=\"{}\" data-source-unit-start=\"{}\" data-tatechuyoko-candidate=\"{}\" data-character-spacing-percent-candidate=\"60\" data-decoded=\"false\" data-geometry-decoded=\"false\" x=\"{:.3}\" y=\"{y:.3}\" writing-mode=\"{mode}\" text-anchor=\"{anchor}\" font-family=\"{}\" font-size=\"{:.3}\" letter-spacing=\"{:.3}\" fill=\"#111111\" xml:space=\"preserve\">{}</text>", run.record, run.fragment.source_span.as_ref().map_or(0, TextSourceSpan::unit_start), run.placement == VerticalPlacement::Tatechuyoko, x, escape_xml(font_family), run.font_size, run.spacing, escape_xml(&run.fragment.text)));
    }
}

pub(crate) fn push_native_vertical_layer_json(
    output: &mut String,
    sources: &mut Vec<String>,
    runs: &[NativeVerticalRun],
    font_family: &str,
) {
    for run in runs {
        let source_id = sources.len();
        let (x, y) = run.origin();
        let vertical = run.placement == VerticalPlacement::Flow;
        let tate = run.placement == VerticalPlacement::Tatechuyoko;
        output.push_str(&format!(",{{\"type\":\"textRun\",\"bbox\":{{\"x\":{:.3},\"y\":{:.3},\"width\":{:.3},\"height\":{:.3}}},\"text\":{},\"baseline\":{:.3},\"fontSize\":{:.3},\"fontFamily\":{},\"isVertical\":{},\"orientation\":{},\"rotation\":0.0,\"textAnchor\":{},\"anchorX\":{x:.3},\"tatechuyokoCandidate\":{},\"characterSpacingPercentCandidate\":60,\"lineMarkRecordIndex\":{},\"projectionKind\":\"nativeVerticalCandidate\",\"decoded\":false,\"geometryDecoded\":false,\"positionsDecoded\":false,\"source\":",run.column - run.font_size / 2.0, run.top, run.font_size, if vertical { run.advance } else { run.font_size }, json_string(&run.fragment.text), if vertical { run.column } else { y }, run.font_size, json_string(font_family), vertical, json_string(run.placement.mode()), json_string(run.placement.anchor()), tate, run.record));
        push_page_layer_source_span_json(output, source_id, &run.fragment);
        output.push('}');
        push_page_layer_text_source_json(sources, source_id, &run.fragment);
    }
}
