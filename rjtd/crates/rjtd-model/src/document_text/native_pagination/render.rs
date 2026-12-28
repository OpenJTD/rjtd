use super::source::*;
use crate::*;
mod indexed;
mod measured;

/// Physical source lines retain paragraph/character addressing, not table rows.
pub(crate) struct NativePageLinePlan {
    page: usize,
    record: usize,
    paragraph: Option<usize>,
    start: usize,
    end: usize,
    fullwidth: bool,
    indexed_top_mm100: Option<u32>,
    compact_format: Option<(JtdParagraphFormat, u16)>,
}

impl PageTextLine {
    pub(crate) fn native_line_top(
        &self,
        document: &Document,
        layout: PageLayout,
        page_number: usize,
    ) -> Option<f32> {
        if let Some(offset) = self.indexed_top_mm100 {
            return Some(layout.margin_top_px() + hundredth_millimeters_to_css_px(offset));
        }
        native_rule_line_placement(document, layout, self.native_line_mark_index?)
            .filter(|(page, _, _)| *page == page_number)
            .map(|(_, top, _)| top)
    }
}

pub(crate) fn native_page_line_plan(
    document: &Document,
    layout: PageLayout,
    writing_mode: WritingMode,
) -> Option<Vec<NativePageLinePlan>> {
    let sections = native_section_layouts(document, layout);
    if document
        .unknown_styles()
        .iter()
        .any(|style| style.name() == Some(PAGE_LAYOUT_STYLE_PATH))
        && sections.is_none()
    {
        return None;
    }
    if (writing_mode.is_vertical()
        && modern_source_writing_mode(document) != Some(WritingMode::VerticalRl))
        || !layout.has_source_margins()
    {
        return None;
    }
    let flow = document.document_text_flow()?;
    if flow.source_span().unit_start() != rjtd_core::layout_mark::line_mark::BASE_UNIT {
        if writing_mode.is_vertical() || sections.is_some() {
            return None;
        }
        return indexed::plan(document, layout, flow);
    }
    if sections.is_none() && document.compact_page_setup().is_some() {
        return measured::plan(document, flow);
    }
    // A named TextV.01 body can reach the same 16-bit reset boundary as
    // QLST. Use the checked 0915 plan only for a positive terminal reset.
    if !writing_mode.is_vertical()
        && sections.is_none()
        && indexed::has_positive_reset(flow)
        && let Some(plan) = indexed::plan(document, layout, flow)
    {
        return Some(plan);
    }
    let has_rules = flow
        .events()
        .iter()
        .any(|event| native_rule_parent_offset(event).is_some());
    let supported = if has_rules || writing_mode.is_vertical() {
        native_rule_character_supported
    } else {
        saved_body_character
    };
    let toc_scope = native_toc_source_scope(document);
    let fields = document.text_field_candidates();
    let tatechuyoko = document.tatechuyoko_candidates();
    if writing_mode.is_vertical() && (has_rules || !fields.is_empty()) {
        return None;
    }
    if has_rules && !native_rule_grid_admitted(document, layout, writing_mode) {
        return None;
    }
    let mut groups = Vec::new();
    let mut event_index = 0;
    while let Some(event) = flow.events().get(event_index) {
        if !has_rules
            && !writing_mode.is_vertical()
            && let Some(group) = flow.events().get(event_index..event_index + 9)
            && grouped_ruby_events(group)
        {
            groups.push(group);
            event_index += group.len();
            continue;
        }
        if let Some(end) = native_tatechuyoko_end(&tatechuyoko, event.unit_start()) {
            while flow
                .events()
                .get(event_index)
                .is_some_and(|event| event.unit_start() < end)
            {
                event_index += 1;
            }
            continue;
        }
        if !has_rules
            && let Some(end) = native_field_end(&fields, flow.events(), event.unit_start())
        {
            while flow
                .events()
                .get(event_index)
                .is_some_and(|event| event.unit_start() < end)
            {
                event_index += 1;
            }
            continue;
        }
        if !has_rules
            && inline_cache_group(
                flow.events()
                    .get(event_index..event_index + 4)
                    .unwrap_or(&[]),
            )
        {
            event_index += 4;
            continue;
        }
        if match event.kind() {
            DocumentTextFlowKind::Text => event.text().chars().any(|c| c != '\n' && !supported(c)),
            DocumentTextFlowKind::Record => {
                !(native_rule_parent_offset(event).is_some()
                    || native_rule_fixed_pitch(event).is_some()
                    || native_paragraph_attributes(event).is_some()
                    || (!has_rules && heading_or_number_record(event))
                    || (!has_rules && sections.is_some() && native_section_marker(event).is_some())
                    || (!has_rules
                        && toc_scope.is_some_and(|(from, to)| {
                            from <= event.unit_start() && event.unit_end() <= to
                        })
                        && native_toc_context_record(event))
                    || (has_rules && event.record_class() == Some(0x0030)))
            }
            DocumentTextFlowKind::Control => {
                event.code() != Some(0x000e) && (event.code() != Some(0x000c) || has_rules)
            }
            _ => true,
        } {
            return None;
        }
        event_index += 1;
    }
    let runs = source_runs(document, !groups.is_empty())?;
    let resolver = document_text_style_resolver(document)?;
    let default_font = document_default_font_size_px(document)?;
    let intervals = native_page_source_intervals(document)?;
    // The matched plain control has a single text event and saved full
    // rows. Never apply its advances to arbitrary horizontal text.
    let columns = (layout.body_width_px() / default_font).floor() as usize;
    let plain_grid = matches!(flow.events(), [e] if e.kind() == DocumentTextFlowKind::Text
        && !e.text().contains('\n'))
        && intervals.len() > 1
        && intervals[..intervals.len() - 1]
            .iter()
            .all(|r| r.unit_end - r.unit_start == columns);
    let mut fullwidth = (!groups.is_empty() || plain_grid)
        && !writing_mode.is_vertical()
        && sections.is_none()
        && fields.is_empty()
        && tatechuyoko.is_empty()
        && raw_stream_bytes(document, "/LineMark").is_some_and(|s| s.starts_with(&[9, 0x15]))
        && document.character_spacing_percent_candidate().is_none()
        && crate::document_text_text_style::document_view_style_payload(document, 0x1002)
            .and_then(view_margin_writing_mode)
            == Some(WritingMode::Horizontal);
    for (_, _, span, text) in &runs {
        let visible_span = native_rule_visible_span(text, span);
        let font = document_text_font_size(&resolver, &visible_span, Some(default_font))?;
        if fullwidth {
            fullwidth = font.px == default_font
                && fullwidth_text(text)
                && document_text_character_style(document, &resolver, &visible_span)
                    .script
                    .is_none();
        }
    }
    if !groups.is_empty() {
        if !fullwidth
            || flow
                .events()
                .iter()
                .filter(|e| e.kind() != DocumentTextFlowKind::Text)
                .count()
                != groups.len() * 9
        {
            return None;
        }
        verify_fullwidth_rows(document, &groups, &intervals, &resolver)?;
    }
    let mut plan = Vec::with_capacity(intervals.len());
    let mut previous_page = 0;
    for (expected_record, interval) in intervals.iter().enumerate() {
        let source = native_page_source_line_range(interval, &runs)?;
        let (page, _, _) = native_rule_line_placement(document, layout, source.record)?;
        let page = page.checked_sub(1)?;
        if expected_record == 0 && page != 0 {
            return None;
        }
        if page != previous_page && page != previous_page + 1 {
            return None;
        }
        previous_page = page;
        plan.push(NativePageLinePlan {
            page,
            record: source.record,
            paragraph: source.paragraph,
            start: source.start,
            end: source.end,
            fullwidth,
            indexed_top_mm100: None,
            compact_format: None,
        });
    }
    Some(plan)
}

// This is a saved horizontal text profile. Do not widen admission for
// ruled cells, vertical text or arbitrary controls.
fn saved_body_character(c: char) -> bool {
    native_rule_character_supported(c) || matches!(c, '■' | '※' | '―' | '\u{20000}'..='\u{2a6df}')
}

fn fullwidth_text(text: &str) -> bool {
    text.chars().all(|c| {
        matches!(c as u32, 0x3000..=0x3002 | 0x3005..=0x3011 | 0x3014..=0x301b |
            0x3041..=0x3096 | 0x309d..=0x309e | 0x30a1..=0x30fe | 0x3400..=0x9fff |
            0xff01..=0xff60 | 0x20000..=0x2a6df | 0x25a0 | 0x203b | 0x2015)
    })
}

/// Require each whole group to match one saved row and its current model base.
/// This profile has no rule grid, fields, other record types or styled readings.
fn verify_fullwidth_rows(
    document: &Document,
    groups: &[&[DocumentTextFlowEvent]],
    intervals: &[ShanaiLanLineMarkInterval],
    resolver: &rjtd_core::document_text::DocumentTextStyleResolver,
) -> Option<()> {
    let mut ruby = document
        .blocks()
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some(p.inlines()),
            _ => None,
        })
        .flatten()
        .filter_map(|i| match i {
            Inline::Ruby(r) => Some(r),
            _ => None,
        });
    for group in groups {
        let base = &group[3];
        let reading = &group[7];
        let r = ruby.next()?;
        let row = intervals.partition_point(|i| i.unit_end <= group[0].unit_start());
        let interval = intervals.get(row)?;
        if interval.unit_start > group[0].unit_start()
            || interval.unit_end < group[8].unit_end()
            || base.text().is_empty()
            || !base.text().chars().all(saved_body_character)
            || r.base_text() != base.text()
            || r.annotation_text() != reading.text()
            || Some(r.annotation_selector()) != reading.selector()
            || r.base_source_span()?.unit_start() != base.unit_start() + 1
            || !plain_ruby_reading(resolver, reading)
        {
            return None;
        }
    }
    ruby.next().is_none().then_some(())
}

pub(crate) fn native_page_output_shape(plan: &[NativePageLinePlan]) -> PageOutputShape {
    PageOutputShape {
        pages: plan.last().map_or(1, |line| line.page + 1),
        lines: plan.len(),
    }
}

pub(crate) fn native_pages_from_plan(
    document: &Document,
    plan: &[NativePageLinePlan],
) -> Vec<Vec<PageTextLine>> {
    let mut pages = vec![Vec::new(); native_page_output_shape(plan).pages];
    let paragraphs = document_paragraph_texts(document);
    // A single paragraph can span thousands of rows. Consume contiguous
    // ranges once, including when the next row belongs to another page.
    let mut next = None;
    let mut remaining = "".chars();
    for (index, entry) in plan.iter().enumerate() {
        let text = entry
            .paragraph
            .and_then(|index| paragraphs.get(index))
            .map(|&(paragraph, ref text)| {
                let skip = if next == Some((paragraph, entry.start)) {
                    0
                } else {
                    remaining = text.chars();
                    entry.start
                };
                next = Some((paragraph, entry.end));
                remaining
                    .by_ref()
                    .skip(skip)
                    .take(entry.end - entry.start)
                    .collect()
            })
            .unwrap_or_default();
        let mut line = PageTextLine::new(text, entry.paragraph, entry.start, entry.end);
        line.native_line_mark_index = Some(entry.record);
        line.indexed_top_mm100 = entry.indexed_top_mm100;
        line.compact_format = entry.compact_format;
        if entry.fullwidth && entry.paragraph.is_some() {
            line.fullwidth_row_continues =
                Some(plan.get(index + 1).is_some_and(|next| {
                    next.paragraph == entry.paragraph && next.start == entry.end
                }));
        }
        pages[entry.page].push(line);
    }
    pages
}
