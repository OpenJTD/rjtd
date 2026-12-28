//! Saved 0915 rows address a named body or concatenated QLST payloads.
//! Their offsets exclude style data, padding, directory and terminal index.
use super::*;
use rjtd_core::document_text::DocumentTextSourceSpan;
use rjtd_core::layout_mark::line_mark::{BASE_UNIT, LineMarkDeltas};

fn reset(units: usize) -> i16 {
    (units as i16).wrapping_neg().wrapping_sub(2)
}

pub(super) fn has_positive_reset(flow: &DocumentTextFlow) -> bool {
    let span = flow.source_span();
    reset(span.unit_end() - span.unit_start()) > 0
        && matches!(flow.events(), [e] if e.kind() == DocumentTextFlowKind::Text)
}

pub(super) fn plan(
    document: &Document,
    layout: PageLayout,
    flow: &DocumentTextFlow,
) -> Option<Vec<NativePageLinePlan>> {
    let line = raw_stream_bytes(document, "/LineMark")?;
    let mark = document.page_marks().first()?;
    if !line.starts_with(&[9, 0x15])
        || mark.family() != "fixed84"
        || mark.header_stride() != 16
        || document.character_spacing_percent_candidate().is_some()
        || crate::document_text_text_style::document_view_style_payload(document, 0x1002)
            .and_then(view_margin_writing_mode)
            != Some(WritingMode::Horizontal)
    {
        return None;
    }
    let bytes = document_text_raw_stream(document)?;
    let spans = if flow.source_span().unit_start() == BASE_UNIT {
        let span = map_document_text(bytes).content_span()?;
        if span.unit_start() != BASE_UNIT || span.unit_end() != flow.source_span().unit_end() {
            return None;
        }
        vec![span]
    } else {
        ordered_qlst_spans(bytes)?
    };
    let groups = payload_groups(flow, &spans)?;
    let runs = source_runs(document, !groups.is_empty())?;
    let mut rows = saved_rows(line, &spans, checked_visible_units(flow, &runs)?)?;
    let resolver = document_text_style_resolver(document)?;
    let font = document_default_font_size_px(document)?;
    let columns = (layout.body_width_px() / font).floor() as usize;
    let mut fullwidth = true;
    for (_, _, span, text) in &runs {
        if document_text_font_size(&resolver, span, Some(font))?.px != font
            || document_text_character_style(document, &resolver, span)
                .script
                .is_some()
        {
            return None;
        }
        fullwidth &= fullwidth_text(text);
    }
    physical_rows(&mut rows, &spans)?;
    verify_row_boundaries(flow, &rows, &groups)?;
    if !groups.is_empty() {
        if !fullwidth {
            return None;
        }
        verify_fullwidth_rows(document, &groups, &rows, &resolver)?;
    }
    // An inserted or removed empty paragraph leaves the visible runs
    // unchanged. Check the saved paragraph starts against the model too.
    let mut offsets = sequential_offsets();
    let mut paragraph_count = 0;
    let mut plan = Vec::with_capacity(rows.len());
    for (page, entry) in mark.entries().iter().enumerate() {
        let start = entry.line_start()? as usize;
        // The final page can have unused slots and trailing capacity records.
        if start >= rows.len() {
            if plan.len() != rows.len() {
                return None;
            }
            continue;
        }
        let last = (entry.line_end()? as usize).min(rows.len() - 1);
        if entry.index()? as usize != page
            || entry.flags() != Some(0x10000)
            || start != plan.len()
            || last < start
        {
            return None;
        }
        let fields = entry.u16_fields();
        let pitch = native_default_pitch(fields, font)?;
        if fields.get(21) != Some(&pitch) {
            return None;
        }
        for row in &rows[start..=last] {
            let top = u32::try_from(row.record_index - start)
                .ok()?
                .checked_mul(u32::from(pitch))?;
            if (row.flag_word & 1 != 0) != (row.record_index == start)
                || hundredth_millimeters_to_css_px(top) + font > layout.body_height_px() + 0.01
            {
                return None;
            }
            let (paragraph, chars) =
                source_char_range_by(row.unit_start..row.unit_end, &runs, &mut offsets)?;
            let starts_paragraph = row.flag_word & 2 != 0;
            // A saved single LF can now have a matching empty model block.
            let paragraph = paragraph.or_else(|| {
                (starts_paragraph
                    && row.delta() == 1
                    && matches!(
                        document.blocks().get(paragraph_count),
                        Some(Block::Paragraph(p)) if p.inlines().is_empty()
                    ))
                .then_some(paragraph_count)
            });
            paragraph_count += usize::from(starts_paragraph && paragraph.is_some());
            if starts_paragraph != (chars.start == 0)
                || (paragraph.is_none() && row.delta() != 1)
                || paragraph.is_some_and(|index| index + 1 != paragraph_count)
            {
                return None;
            }
            plan.push(NativePageLinePlan {
                page,
                record: row.record_index,
                paragraph,
                start: chars.start,
                end: chars.end,
                fullwidth,
                indexed_top_mm100: Some(top),
                compact_format: None,
            });
        }
    }
    // Full lines establish the grid. Retain the same pitch on the last,
    // shorter line of each paragraph. Other wraps keep backend advances.
    if groups.is_empty() && fullwidth {
        let mut filled = false;
        let grid = plan.iter().enumerate().all(|(i, row)| {
            let width = row.end - row.start;
            filled |= width == columns;
            width == columns
                || (width < columns
                    && plan
                        .get(i + 1)
                        .is_none_or(|next| next.paragraph != row.paragraph))
        });
        if !filled || !grid {
            for row in &mut plan {
                row.fullwidth = false;
            }
        }
    }
    (plan.len() == rows.len() && paragraph_count == document.blocks().len()).then_some(plan)
}

// Rows and physical runs are ordered. Advance through each run once even
// when a single run spans many pages. An offset inside a pair is invalid.
fn sequential_offsets<'a>() -> impl FnMut(&'a str, usize) -> Option<usize> {
    let mut remaining = "".chars();
    let (mut units, mut chars) = (0, 0);
    move |text, target| {
        if target == 0 {
            remaining = text.chars();
            units = 0;
            chars = 0;
        }
        while units < target {
            units += remaining.next()?.len_utf16();
            chars += 1;
        }
        (units == target).then_some(chars)
    }
}

fn checked_visible_units(
    flow: &DocumentTextFlow,
    runs: &[NativeSourceTextRun<'_>],
) -> Option<usize> {
    let visible = flow
        .events()
        .iter()
        .filter(|e| {
            matches!(
                e.kind(),
                DocumentTextFlowKind::Text | DocumentTextFlowKind::Inline
            )
        })
        .flat_map(|e| e.text().chars());
    if runs.is_empty()
        || !visible
            .clone()
            .filter(|c| *c != '\n')
            .eq(runs.iter().flat_map(|r| r.3.chars()))
    {
        return None;
    }
    Some(visible.map(char::len_utf16).sum())
}

fn verify_row_boundaries(
    flow: &DocumentTextFlow,
    rows: &[ShanaiLanLineMarkInterval],
    mut groups: &[&[DocumentTextFlowEvent]],
) -> Option<()> {
    // Blank source lines occupy saved rows, even at run boundaries
    // without a matching model block. Match every LF in the payload
    // to a saved paragraph boundary, including those at a part seam.
    let breaks = flow
        .events()
        .iter()
        .filter(|e| e.kind() == DocumentTextFlowKind::Text)
        .flat_map(|e| {
            e.text()
                .encode_utf16()
                .enumerate()
                .filter_map(move |(i, u)| (u == 10).then_some(e.unit_start() + i + 1))
        });
    let saved = rows
        .windows(2)
        .filter_map(|pair| (pair[1].flag_word & 2 != 0).then_some(pair[0].unit_end));
    if !breaks.eq(saved) {
        return None;
    }
    for row in rows {
        let count = groups.partition_point(|g| g[0].unit_start() < row.unit_end);
        if row.flag_word & !0x1003 != 0 || (row.flag_word & 0x1000 != 0) != (count != 0) {
            return None;
        }
        groups = &groups[count..];
    }
    groups.is_empty().then_some(())
}

fn saved_rows(
    line: &[u8],
    spans: &[DocumentTextSourceSpan],
    visible_units: usize,
) -> Option<Vec<ShanaiLanLineMarkInterval>> {
    let deltas = LineMarkDeltas::new(line);
    let count = deltas.complete_count()?.checked_sub(1)?;
    // A 16-bit reset can look positive in long documents. Require both
    // counts and source coverage before excluding it from the body.
    if read_be32_at(line, 6)? as usize != count + 1
        || read_be32_at(line, 10)? as usize != count + 1
        || read_be32_at(line, 14)? as usize != count
        || deltas.record(count)? != (reset(visible_units), 2)
    {
        return None;
    }
    let mut rows: Vec<_> = deltas.intervals().take(count).collect();
    let end = spans.iter().try_fold(BASE_UNIT, |n, s| {
        n.checked_add(s.unit_end() - s.unit_start())
    })?;
    if rows.len() != count
        || rows.first()?.flag_word & 3 != 3
        || rows.last()?.unit_end != end.checked_add(1)?
    {
        return None;
    }
    // The last row includes the implicit terminator, which has no payload.
    rows.last_mut()?.unit_end = end;
    Some(rows)
}

fn payload_groups<'a>(
    flow: &'a DocumentTextFlow,
    spans: &[DocumentTextSourceSpan],
) -> Option<Vec<&'a [DocumentTextFlowEvent]>> {
    let events = flow.events();
    let mut groups = Vec::new();
    for span in spans {
        let start = events.partition_point(|e| e.unit_end() <= span.unit_start());
        let end = events.partition_point(|e| e.unit_start() < span.unit_end());
        let mut body = events.get(start..end)?;
        if body.first()?.unit_start() != span.unit_start()
            || body.last()?.unit_end() != span.unit_end()
        {
            return None;
        }
        while let Some(event) = body.first() {
            if event.kind() == DocumentTextFlowKind::Text
                && event
                    .text()
                    .chars()
                    .all(|c| c == '\n' || saved_body_character(c))
            {
                body = &body[1..];
            } else {
                groups.push(body.get(..9).filter(|g| grouped_ruby_events(g))?);
                body = &body[9..];
            }
        }
    }
    Some(groups)
}
