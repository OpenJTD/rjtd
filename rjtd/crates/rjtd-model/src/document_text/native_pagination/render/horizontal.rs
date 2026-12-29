//! Fixed84 placement over the same checked source rows for both storage forms.
use super::*;
use rjtd_core::document_text::DocumentTextStyleResolver;

pub(super) fn plan(
    doc: &Document,
    layout: PageLayout,
    flow: &DocumentTextFlow,
) -> std::result::Result<Vec<NativePageLinePlan>, Rejection> {
    if crate::document_text_text_style::document_view_style_payload(doc, 0x1002)
        .and_then(view_margin_writing_mode)
        != Some(WritingMode::Horizontal)
    {
        return Err(reject("writing-mode"));
    }
    let [mark] = doc.page_marks() else {
        return Err(reject("page-mark-count"));
    };
    // Header counters can omit trailing capacity records. They must
    // agree with each other and cover every page that actually owns rows.
    let last_page = mark.header_last_index() as usize;
    if mark.family() != "fixed84"
        || mark.header_stride() != 16
        || last_page >= mark.entries().len()
        || ![last_page, last_page + 1].contains(&(mark.header_count() as usize))
    {
        return Err(reject("page-header"));
    }
    let rows = saved::rows(doc, flow)?;
    let resolver = document_text_style_resolver(doc).ok_or(reject("style-map"))?;
    let font = document_default_font_size_px(doc).ok_or(reject("default-font"))?;
    let bytes = document_text_raw_stream(doc).ok_or(reject("missing-body"))?;
    let mut styles = resolver.source_ranges().peekable();
    let mut plan = Vec::with_capacity(rows.len());
    for (page, entry) in mark.entries().iter().enumerate() {
        let start = entry.line_start().ok_or(reject("page-start"))? as usize;
        if start >= rows.len() {
            // Trailing capacity has no text or rendered page.
            if plan.len() != rows.len() {
                return Err(reject("page-coverage").at(plan.len()));
            }
            continue;
        }
        let last = (entry.line_end().ok_or(reject("page-end"))? as usize).min(rows.len() - 1);
        if page > last_page
            || entry.index() != Some(page as u32)
            || entry.flags() != Some(0x10000)
            || start != plan.len()
            || last < start
        {
            return Err(reject("page-range").at(start));
        }
        let fields = entry.u16_fields();
        let pitch = native_default_pitch(fields, font)
            .filter(|p| fields.get(21) == Some(p))
            .ok_or(reject("page-pitch").at(start))?;
        let mut top = 0u32;
        for row in &rows[start..=last] {
            let source = &row.source;
            if (row.flags & 1 != 0) != (source.record == start) {
                return Err(reject("page-flag").at(source.record));
            }
            let (height, uniform_size) =
                row_style(flow, doc, bytes, &resolver, font, source, &mut styles)
                    .map_err(|e| e.at(source.record))?;
            let extra = ((height - font) * 2540.0 / 96.0).round() as u32;
            if hundredth_millimeters_to_css_px(top) + height > layout.body_height_px() + 0.01 {
                return Err(reject("page-overflow").at(source.record));
            }
            plan.push(NativePageLinePlan {
                page,
                record: source.record,
                paragraph: source.paragraph,
                start: source.start,
                end: source.end,
                grid_columns: uniform_size
                    .map(|size| (layout.body_width_px() / size).floor() as usize),
                indexed_top_mm100: Some(top),
                compact_format: None,
            });
            top = top
                .checked_add(u32::from(pitch) + extra)
                .ok_or(reject("page-overflow"))?;
        }
    }
    if plan.len() != rows.len() {
        return Err(reject("page-coverage").at(plan.len()));
    }
    for lines in plan.chunk_by_mut(|a, b| a.paragraph == b.paragraph) {
        let Some(index) = lines[0].paragraph else {
            continue;
        };
        let Some(Block::Paragraph(paragraph)) = doc.blocks().get(index) else {
            return Err(reject("paragraph-binding").at(lines[0].record));
        };
        let ruby = lines.iter().any(|row| rows[row.record].flags & 0x1000 != 0);
        confirm_grid(lines, paragraph, ruby);
    }
    Ok(plan)
}

// Complete rows can corroborate an estimated pitch. Allow a single spare
// cell only when consecutive continued rows repeat the same measure.
// Grouped readings account for extra space independently of base length.
fn confirm_grid(lines: &mut [NativePageLinePlan], paragraph: &Paragraph, ruby: bool) {
    // Count through the entire row even after a non-cell glyph so the next
    // row starts at the correct character. Never infer a grid from a Latin
    // run that happens to have the expected number of characters.
    let mut text = paragraph.visible_text_fragments().flat_map(str::chars);
    for row in lines.iter_mut() {
        let width = row.end - row.start;
        let cells = text
            .by_ref()
            .take(width)
            .filter(|&c| grid_character(c))
            .count();
        if width == 0 || cells != width {
            row.grid_columns = None;
        }
    }
    let last = lines.len() - 1;
    let mut previous = None;
    let mut confirmed = None;
    for i in 0..lines.len() {
        let row = &lines[i];
        let Some(columns) = row.grid_columns else {
            previous = None;
            continue;
        };
        let width = row.end - row.start;
        let matches_next = lines.get(i + 1).is_some_and(|next| {
            i + 1 < last && next.grid_columns == Some(columns) && next.end - next.start == width
        });
        let repeated = matches_next || previous == Some((columns, width));
        let filled = width == columns || (width + 1 == columns && repeated);
        let tail = i == last && confirmed == Some(columns);
        if filled && i < last {
            confirmed = Some(columns);
        }
        if width > columns || !(ruby || (i < last && filled) || tail) {
            lines[i].grid_columns = None;
        }
        previous = Some((columns, width));
    }
}

// Walk style ranges once in physical order. A size change affects only the
// relevant row's metrics. Ambiguous font properties still reject placement.
fn row_style(
    flow: &DocumentTextFlow,
    doc: &Document,
    bytes: &[u8],
    resolver: &DocumentTextStyleResolver,
    font: f32,
    row: &NativeSourceLineRange,
    styles: &mut std::iter::Peekable<impl Iterator<Item = std::ops::Range<usize>>>,
) -> std::result::Result<(f32, Option<f32>), Rejection> {
    let (start, end) = row.source_units;
    let mut height = font;
    let mut uniform = true;
    let mut first_size = None;
    for event in flow.events_overlapping(start..end) {
        let (mut from, to) = match event.kind() {
            DocumentTextFlowKind::Text => {
                (start.max(event.unit_start()), end.min(event.unit_end()))
            }
            DocumentTextFlowKind::Inline => (event.unit_start() + 1, event.unit_end() - 1),
            DocumentTextFlowKind::SkippedInline => {
                if !plain_ruby_reading(resolver, event) {
                    return Err(reject("ruby-style"));
                }
                continue;
            }
            _ => continue,
        };
        // A ruby base is a single paint fragment. Unlike ordinary text it
        // cannot be silently split around an interior size change.
        if event.kind() == DocumentTextFlowKind::Inline {
            let base = text_source_span_from_document_text_units(from, to);
            document_text_font_size(resolver, &base, Some(font)).ok_or(reject("ruby-style"))?;
        }
        while from < to {
            while styles.next_if(|r| r.end <= from).is_some() {}
            let range = styles
                .peek()
                .filter(|r| r.start <= from)
                .ok_or(reject("style-coverage"))?;
            let stop = range.end.min(to);
            if stop < to && matches!(read_be16_at(bytes, stop * 2), Some(0xdc00..=0xdfff)) {
                return Err(reject("style-boundary"));
            }
            let span = text_source_span_from_document_text_units(from, stop);
            let size = document_text_font_size(resolver, &span, Some(font))
                .ok_or(reject("font-size"))?
                .px;
            let script = document_text_character_style(doc, resolver, &span).script;
            height = height.max(size);
            uniform &= *first_size.get_or_insert(size) == size && script.is_none();
            from = stop;
        }
    }
    Ok((height, first_size.filter(|_| uniform)))
}

// Eligibility for estimated full-cell origins only. A character outside
// these ranges keeps its saved break and uses ordinary glyph advances.
fn grid_character(c: char) -> bool {
    matches!(
        c as u32,
        0x2010..=0x2027 | 0x2030..=0x203b | 0x25a0..=0x25ff
        | 0x3000..=0x3002 | 0x3005..=0x3011 | 0x3014..=0x301b
        | 0x3041..=0x3096 | 0x309d..=0x309e | 0x30a1..=0x30fe
        | 0x3400..=0x9fff | 0xff01..=0xff60 | 0x20000..=0x2a6df
    )
}
