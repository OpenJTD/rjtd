use super::saved::{self, Rejection, reject};
use super::source::*;
use crate::*;
mod horizontal;
mod measured;
mod reflow;
pub(crate) use reflow::horizontal_reflow;

/// Physical source lines retain paragraph/character addressing, not table rows.
pub(crate) struct NativePageLinePlan {
    page: usize,
    record: usize,
    paragraph: Option<usize>,
    start: usize,
    end: usize,
    grid_columns: Option<usize>,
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
        if let Some(offset) = self.indexed_top_mm100.or(self.fallback_top_mm100) {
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
    checked_plan(document, layout, writing_mode).ok()
}

impl DocumentCore {
    /// Text-free evidence for the native line planner. Other projections
    /// (such as legacy pages) can still run when this candidate is rejected.
    pub fn saved_pagination_diagnostic(&self) -> String {
        match checked_plan(&self.document, self.page_layout(), self.writing_mode()) {
            Ok(plan) => {
                let shape = native_page_output_shape(&plan);
                let profile = match plan.first() {
                    Some(line) if line.compact_format.is_some() => "compact",
                    Some(line)
                        if line.indexed_top_mm100.is_some()
                            && self.document.page_marks().is_empty() =>
                    {
                        "horizontal-0915-estimated-pages"
                    }
                    Some(line) if line.indexed_top_mm100.is_some() => "horizontal-0915",
                    _ => "specialized",
                };
                format!(
                    "saved-pagination\tstatus=accepted\tprofile={profile}\trows={}\tpages={}",
                    shape.lines, shape.pages
                )
            }
            Err(failure) => format!("saved-pagination\tstatus=rejected\treason={failure}"),
        }
    }
}

fn checked_plan(
    document: &Document,
    layout: PageLayout,
    writing_mode: WritingMode,
) -> std::result::Result<Vec<NativePageLinePlan>, Rejection> {
    let sections = native_section_layouts(document, layout).is_some();
    if document
        .unknown_styles()
        .iter()
        .any(|style| style.name() == Some(PAGE_LAYOUT_STYLE_PATH))
        && !sections
    {
        return Err(reject("section-layout"));
    }
    if writing_mode.is_vertical()
        && modern_source_writing_mode(document) != Some(WritingMode::VerticalRl)
    {
        return Err(reject("writing-mode"));
    }
    if !layout.has_source_margins() {
        return Err(reject("source-margins"));
    }
    let flow = document
        .document_text_flow()
        .ok_or(reject("missing-body"))?;
    let named = flow.source_span().unit_start() == rjtd_core::layout_mark::line_mark::BASE_UNIT;
    if named && !sections && document.compact_page_setup().is_some() {
        return measured::plan(document, flow).ok_or(reject("compact-layout"));
    }
    if raw_stream_bytes(document, "/LineMark").is_none() {
        return Err(reject("missing-line-mark"));
    }
    if !writing_mode.is_vertical()
        && !sections
        && document.character_spacing_percent_candidate().is_none()
        && saved::is_body(document, flow)
    {
        return horizontal::plan(document, layout, flow);
    }
    if !named {
        return Err(reject("unsupported-indexed-layout"));
    }
    specialized_plan(document, layout, writing_mode, flow, sections)
        .ok_or(reject("unsupported-layout"))
}

// Keep the distinct record and placement rules for tables, vertical text,
// fields, explicit paragraph formats, tracking and older mark families.
fn specialized_plan(
    document: &Document,
    layout: PageLayout,
    writing_mode: WritingMode,
    flow: &DocumentTextFlow,
    sections: bool,
) -> Option<Vec<NativePageLinePlan>> {
    let has_rules = flow
        .events()
        .iter()
        .any(|event| native_rule_parent_offset(event).is_some());
    let toc_scope = native_toc_source_scope(document);
    let fields = document.text_field_candidates();
    let tatechuyoko = document.tatechuyoko_candidates();
    if writing_mode.is_vertical() && (has_rules || !fields.is_empty()) {
        return None;
    }
    if has_rules && !native_rule_grid_admitted(document, layout, writing_mode) {
        return None;
    }
    let mut event_index = 0;
    while let Some(event) = flow.events().get(event_index) {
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
            DocumentTextFlowKind::Text => event
                .text()
                .chars()
                .any(|c| c != '\n' && !native_rule_character_supported(c)),
            DocumentTextFlowKind::Record => {
                !(native_rule_parent_offset(event).is_some()
                    || native_rule_fixed_pitch(event).is_some()
                    || native_paragraph_attributes(event).is_some()
                    || (!has_rules && heading_or_number_record(event))
                    || (!has_rules && sections && native_section_marker(event).is_some())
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
    let runs = native_page_source_runs(document)?;
    let resolver = document_text_style_resolver(document)?;
    let default_font = document_default_font_size_px(document)?;
    let intervals = native_page_source_intervals(document)?;
    for (_, _, span, text) in &runs {
        let visible_span = native_rule_visible_span(text, span);
        document_text_font_size(&resolver, &visible_span, Some(default_font))?;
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
            grid_columns: None,
            indexed_top_mm100: None,
            compact_format: None,
        });
    }
    Some(plan)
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
        if entry.grid_columns.is_some() && entry.paragraph.is_some() {
            line.fullwidth_row_continues =
                Some(plan.get(index + 1).is_some_and(|next| {
                    next.paragraph == entry.paragraph && next.start == entry.end
                }));
        }
        pages[entry.page].push(line);
    }
    pages
}
