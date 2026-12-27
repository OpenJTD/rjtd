use super::*;
use crate::*;

pub(crate) fn page_text_line_fragments(
    document: &Document,
    line: &PageTextLine,
) -> Vec<PageLayerTextFragment> {
    let Some(paragraph_index) = line.paragraph_index() else {
        return vec![PageLayerTextFragment {
            text: line.text().to_string(),
            paragraph_index: None,
            char_start: line.char_start(),
            char_end: line.char_end(),
            source_span: None,
            ruby_annotation: None,
        }];
    };

    let Some(paragraph) = paragraph_by_index(document, paragraph_index) else {
        return Vec::new();
    };
    let mut fragments = paragraph_line_fragments(
        paragraph,
        paragraph_index,
        line.char_start(),
        line.char_end(),
    );
    let source_text = fragments
        .iter()
        .map(|fragment| fragment.text.as_str())
        .collect::<String>();
    if !source_text.is_empty() && line.text().starts_with(&source_text) {
        let source_len = source_text.chars().count();
        let suffix = line.text().chars().skip(source_len).collect::<String>();
        if !suffix.is_empty() {
            let suffix_len = suffix.chars().count();
            fragments.push(PageLayerTextFragment {
                text: suffix,
                paragraph_index: None,
                char_start: line.char_start() + source_len,
                char_end: line.char_start() + source_len + suffix_len,
                source_span: None,
                ruby_annotation: None,
            });
        }
    }
    fragments
}

pub(crate) fn page_text_line_style_fragments(
    document: &Document,
    line: &PageTextLine,
    resolver: Option<&rjtd_core::document_text::DocumentTextStyleResolver>,
) -> Vec<PageLayerTextFragment> {
    let fragments = page_text_line_fragments(document, line);
    if line
        .recorded_column
        .and_then(RecordedColumn::cell_pitch)
        .is_some()
    {
        // An explicit manuscript grid has a pitch independent of the type
        // size. Keep each origin and its exact editable source span together.
        let mut cells = Vec::new();
        for f in fragments {
            let mut unit = f.source_span.as_ref().map(TextSourceSpan::unit_start);
            for (i, ch) in f.text.chars().enumerate() {
                let start = f.char_start + i;
                let source_span =
                    unit.map(|u| text_source_span_from_document_text_units(u, u + ch.len_utf16()));
                unit = source_span.as_ref().map(TextSourceSpan::unit_end);
                cells.push(PageLayerTextFragment {
                    text: ch.to_string(),
                    paragraph_index: f.paragraph_index,
                    char_start: start,
                    char_end: start + 1,
                    source_span,
                    ruby_annotation: None,
                });
            }
        }
        return cells;
    }
    let Some(resolver) = resolver else {
        return fragments;
    };
    resolved_style_fragments(document, fragments, resolver)
}

pub(crate) fn resolved_style_fragments(
    document: &Document,
    fragments: Vec<PageLayerTextFragment>,
    resolver: &rjtd_core::document_text::DocumentTextStyleResolver,
) -> Vec<PageLayerTextFragment> {
    fragments
        .into_iter()
        .flat_map(|mut fragment| {
            if let Some(span) = fragment
                .source_span
                .as_ref()
                .and_then(|span| native_visible_text_span(document, &fragment.text, span))
            {
                fragment.source_span = Some(span);
            }
            split_text_style_fragments(fragment, resolver)
        })
        .collect()
}

fn split_text_style_fragments(
    fragment: PageLayerTextFragment,
    resolver: &rjtd_core::document_text::DocumentTextStyleResolver,
) -> Vec<PageLayerTextFragment> {
    let Some(span) = fragment.source_span.as_ref() else {
        return vec![fragment];
    };
    if fragment.ruby_annotation.is_some()
        || span.unit_end().checked_sub(span.unit_start())
            != Some(fragment.text.encode_utf16().count())
    {
        return vec![fragment];
    }
    let mut cuts = vec![0];
    let mut unit = span.unit_start();
    let mut previous = resolver.style_at_unit(unit);
    for (index, character) in fragment.text.chars().enumerate() {
        let style = resolver.style_at_unit(unit);
        if style != previous {
            cuts.push(index);
        }
        previous = style;
        unit += character.len_utf16();
    }
    cuts.push(fragment.text.chars().count());
    cuts.windows(2)
        .map(|range| PageLayerTextFragment {
            text: text_by_char_range(&fragment.text, range[0], range[1]),
            paragraph_index: fragment.paragraph_index,
            char_start: fragment.char_start + range[0],
            char_end: fragment.char_start + range[1],
            source_span: Some(source_span_for_char_range(
                &fragment.text,
                span,
                range[0],
                range[1],
            )),
            ruby_annotation: None,
        })
        .collect()
}

pub(crate) fn text_line_font_size(
    resolver: Option<&rjtd_core::document_text::DocumentTextStyleResolver>,
    fragments: &[PageLayerTextFragment],
    default_font_size: Option<f32>,
) -> f32 {
    fragments
        .iter()
        .map(|fragment| {
            resolver
                .zip(fragment.source_span.as_ref())
                .and_then(|(resolver, span)| {
                    document_text_font_size(resolver, span, default_font_size)
                })
                .map_or(APP_FONT_SIZE_PX, |size| size.px)
        })
        .reduce(f32::max)
        .unwrap_or(APP_FONT_SIZE_PX)
}

pub(crate) fn paragraph_line_fragments(
    paragraph: &Paragraph,
    paragraph_index: usize,
    line_start: usize,
    line_end: usize,
) -> Vec<PageLayerTextFragment> {
    let mut fragments = Vec::new();
    let mut paragraph_offset = 0usize;

    for inline in paragraph.inlines() {
        let (text, source_span, ruby_annotation) = match inline {
            Inline::Text(run) => (run.text(), run.source_span(), None),
            Inline::Ruby(ruby) => (ruby.base_text(), ruby.base_source_span(), Some(ruby)),
            Inline::Unknown(_) => ("", None, None),
        };
        let inline_len = text.chars().count();
        let inline_start = paragraph_offset;
        let inline_end = inline_start + inline_len;
        paragraph_offset = inline_end;

        let overlap_start = inline_start.max(line_start);
        let overlap_end = inline_end.min(line_end);
        if overlap_start >= overlap_end {
            continue;
        }

        let relative_start = overlap_start - inline_start;
        let relative_end = overlap_end - inline_start;
        let annotation = ruby_annotation.and_then(|ruby| {
            let reading = ruby_reading_slice(
                ruby.annotation_text(),
                inline_len,
                relative_start,
                relative_end,
            );
            (!reading.is_empty()).then(|| PageRuby {
                text: reading.to_owned(),
                selector: ruby.annotation_selector(),
                below: ruby.below_base_candidate(),
            })
        });
        fragments.push(PageLayerTextFragment {
            text: text_by_char_range(text, relative_start, relative_end),
            paragraph_index: Some(paragraph_index),
            char_start: overlap_start,
            char_end: overlap_end,
            source_span: source_span
                .map(|span| source_span_for_char_range(text, span, relative_start, relative_end)),
            ruby_annotation: annotation,
        });
    }

    fragments
}

/// Combining accents, voiced kana and variation selectors stay with their base.
pub(crate) fn is_text_continuation(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036f | 0x3099..=0x309a | 0xfe00..=0xfe0f
        | 0xff9e..=0xff9f | 0xe0100..=0xe01ef)
}

/// A group reading has no proven per-character correspondence. If a line
/// cuts the base, use the same proportional boundary on both sides of the
/// cut, including across pages. This is a paint estimate, not a text edit.
fn ruby_reading_slice(reading: &str, base_len: usize, start: usize, end: usize) -> &str {
    if start == 0 && end == base_len {
        return reading;
    }
    let starts = reading
        .char_indices()
        .filter(|&(i, c)| i == 0 || !is_text_continuation(c));
    let count = starts.clone().count();
    let boundary = |offset: usize| {
        let n = (offset as u128 * count as u128 / base_len as u128) as usize;
        starts.clone().nth(n).map_or(reading.len(), |(i, _)| i)
    };
    &reading[boundary(start)..boundary(end)]
}

pub(crate) fn text_by_char_range(text: &str, start: usize, end: usize) -> String {
    text.chars().skip(start).take(end - start).collect()
}

/// Physical rows in the controlled fullwidth profile. The marks
/// establish the breaks. Cell widths and justification remain estimates.
#[derive(Clone, Copy)]
pub(crate) struct FullwidthRow {
    cell: f32,
    gap: f32,
    end: usize,
    pub(crate) baseline_raise: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FullwidthRun {
    pub(crate) width: f32,
    pub(crate) advance: f32,
    pub(crate) pitch: f32,
    pub(crate) inset: f32,
}

impl FullwidthRow {
    pub(crate) fn fit(
        line: &PageTextLine,
        layout: PageLayout,
        font: f32,
        fragments: &[PageLayerTextFragment],
    ) -> Option<Self> {
        let wraps = line.fullwidth_row_continues?;
        let width = layout.body_width_px();
        let cells = (width / font).floor();
        if cells < 1.0 {
            return None;
        }
        let cell = width / cells;
        let mut used = 0.0;
        let mut groups = 0;
        for f in fragments {
            used += Self::cells(f) * cell;
            groups += if f.ruby_annotation.is_some() {
                1
            } else {
                f.char_end - f.char_start
            };
        }
        if used > width + 0.01 || groups == 0 {
            return None;
        }
        // Distribute slack only between units on a continued row. A ruby
        // group is a single unit even when the reading is much longer.
        let gap = if wraps && groups > 1 {
            ((width - used) / (groups - 1) as f32).clamp(0.0, cell)
        } else {
            0.0
        };
        Some(Self {
            cell,
            gap,
            end: line.char_end,
            // The reference baselines at two type sizes are about 7/8 em
            // below the row top. The row bounds and pitch stay unchanged.
            baseline_raise: font * 0.125,
        })
    }

    fn cells(fragment: &PageLayerTextFragment) -> f32 {
        let n = (fragment.char_end - fragment.char_start) as f32;
        fragment
            .ruby_annotation
            .as_ref()
            .map_or(n, |r| n.max(r.text.chars().count() as f32 * 0.5))
    }

    pub(crate) fn run(self, fragment: &PageLayerTextFragment) -> FullwidthRun {
        let n = (fragment.char_end - fragment.char_start) as f32;
        let ruby = fragment.ruby_annotation.is_some();
        let width =
            Self::cells(fragment) * self.cell + if ruby { 0.0 } else { (n - 1.0) * self.gap };
        FullwidthRun {
            width,
            advance: width
                + if fragment.char_end == self.end {
                    0.0
                } else {
                    self.gap
                },
            pitch: if n > 1.0 {
                (width - self.cell) / (n - 1.0)
            } else {
                self.cell
            },
            inset: if n == 1.0 {
                (width - self.cell) * 0.5
            } else {
                0.0
            },
        }
    }
}

pub(crate) fn text_width_px(layout: PageLayout, text: &str) -> f64 {
    text.chars()
        .map(|character| display_column_width(character) as f64 * column_width_px(layout))
        .sum()
}

pub(crate) fn text_width_px_for_font_size(font_size: f32, text: &str) -> f64 {
    text.chars()
        .map(|character| display_column_width(character) as f64 * f64::from(font_size) * 0.55)
        .sum()
}

pub(crate) fn vertical_text_advance_px(text: &str) -> f64 {
    text.chars()
        .map(|character| {
            display_column_width(character) as f64 * APP_VERTICAL_DISPLAY_UNIT_PX as f64
        })
        .sum()
}

pub(crate) fn text_positions_px(layout: PageLayout, text: &str) -> Vec<f64> {
    let mut positions = Vec::new();
    let mut x = 0.0;
    positions.push(x);
    for character in text.chars() {
        x += display_column_width(character) as f64 * column_width_px(layout);
        positions.push(x);
    }
    positions
}

pub(crate) fn text_positions_px_for_font_size(font_size: f32, text: &str) -> Vec<f64> {
    let mut positions = Vec::new();
    let mut x = 0.0;
    positions.push(x);
    for character in text.chars() {
        x += display_column_width(character) as f64 * f64::from(font_size) * 0.55;
        positions.push(x);
    }
    positions
}

pub(crate) fn text_positions_px_for_mode(
    layout: PageLayout,
    writing_mode: WritingMode,
    text: &str,
) -> Vec<f64> {
    if !writing_mode.is_vertical() {
        return text_positions_px(layout, text);
    }

    let mut positions = Vec::new();
    let mut y = 0.0;
    positions.push(y);
    for character in text.chars() {
        y += display_column_width(character) as f64 * APP_VERTICAL_DISPLAY_UNIT_PX as f64;
        positions.push(y);
    }
    positions
}

pub(crate) fn fallback_text_fill_color() -> &'static str {
    "#111111"
}

pub(crate) fn fallback_text_origin(layout: PageLayout, document: &Document) -> Option<(f32, f32)> {
    if !document_has_shanai_lan_fdm_command_evidence(document) {
        return None;
    }
    let viewport = fdm_projection_viewport(layout);
    Some((viewport.x, viewport.y))
}

pub(crate) fn text_source_span_from_document_text_units(
    start: usize,
    end: usize,
) -> TextSourceSpan {
    TextSourceSpan::new(start * 2, end * 2, start, end)
}

pub(crate) fn page_frame_text_placement(
    document: &Document,
    layout: PageLayout,
    page_number: usize,
    line_index: usize,
    line: &PageTextLine,
) -> Option<PageLayerTextPlacement> {
    if let Some(slot) = line.recorded_slot {
        return Some(slot.placement());
    }
    let projection = page_frame_projection(document, layout, page_number)?;
    let title_frame = projection
        .shapes
        .iter()
        .find(|shape| shape.role == "titleRoundedFrame");
    let first_bar = projection
        .shapes
        .iter()
        .filter(|shape| shape.role == "horizontalPatternBar")
        .min_by(|left, right| left.y.partial_cmp(&right.y).unwrap_or(Ordering::Equal));

    if line_index == 0 && line.text().contains("制限時間") {
        let title_frame = title_frame?;
        let text_width = text_width_px(layout, line.text()) as f32;
        let x = ((layout.width_px() - text_width) / 2.0).max(layout.margin_px() * 0.5);
        let y = title_frame.y + title_frame.height + PAGE_FRAME_TIME_CAPTION_GAP_PX;
        return Some(PageLayerTextPlacement {
            x: x as f64,
            y: y as f64,
            baseline: (y + APP_FONT_SIZE_PX) as f64,
        });
    }

    if line_index == 0 {
        return None;
    }

    let first_bar = first_bar?;
    let body_x = layout_box_body_anchor_from_document(document, layout)
        .map(|(x, _, _)| x)
        .unwrap_or_else(|| layout.margin_px());
    let y = first_bar.y
        + first_bar.height
        + (APP_LINE_HEIGHT_PX * PAGE_FRAME_TEXT_AFTER_BAR_GAP_LINES)
        + (line_index.saturating_sub(1) as f32 * APP_LINE_HEIGHT_PX);

    Some(PageLayerTextPlacement {
        x: body_x as f64,
        y: y as f64,
        baseline: (y + APP_FONT_SIZE_PX) as f64,
    })
}
