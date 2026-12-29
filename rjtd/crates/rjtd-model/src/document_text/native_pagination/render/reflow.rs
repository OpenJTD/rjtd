//! Estimate horizontal rows only from a complete, source-bound body.
//! This path never supplies a saved record number or repairs a rejected mark.
use super::*;
use horizontal::{RowCursor, grid_character, horizontal_view, style_end};

struct Piece<'a> {
    text: &'a str,
    reading: Option<&'a str>,
    size: f32,
    scale: f32,
}

impl Piece<'_> {
    fn advance(&self, c: char) -> f32 {
        advance_em(c) * self.size * self.scale
    }
}

/// Use the same walk for resource preflight and actual page construction.
/// Preflight retains only the current paragraph's style runs, never row text.
pub(crate) fn horizontal_reflow(
    doc: &Document,
    layout: PageLayout,
    mode: WritingMode,
    mut output: Option<&mut Vec<Vec<PageTextLine>>>,
) -> Option<PageOutputShape> {
    if mode.is_vertical()
        || !layout.has_source_margins()
        || !horizontal_view(doc)
        || doc.compact_page_setup().is_some()
        || doc.character_spacing_percent_candidate().is_some()
        || !doc.table_candidates().is_empty()
        || !doc.object_frame_records().is_empty()
        || !doc.object_stream_candidates().is_empty()
        || raw_stream_bytes(doc, "/Footnote").is_some()
        || doc
            .unknown_styles()
            .iter()
            .any(|s| s.name() == Some(PAGE_LAYOUT_STYLE_PATH))
    {
        return None;
    }
    let flow = doc.document_text_flow()?;
    let (_, groups) = saved::body_groups(doc, flow, true).ok()?;
    let runs = source_runs(doc, !groups.is_empty())?;
    saved::checked_visible_units(flow, &runs)?;
    let mut runs = runs.into_iter();
    let mut groups = groups.into_iter();
    let resolver = document_text_style_resolver(doc)?;
    let mut styles = resolver.source_ranges().peekable();
    let font = document_default_font_size_px(doc)?;
    let bytes = document_text_raw_stream(doc)?;
    let mut cursor = RowCursor::estimated(doc, layout, font);
    let forced = if flow
        .events()
        .iter()
        .any(|event| event.code() == Some(DOCUMENT_TEXT_PAGE_BREAK_CONTROL))
    {
        projected_page_breaks(doc)
    } else {
        BTreeMap::new()
    };
    let mut new_page = false;
    let mut shape = PageOutputShape::default();

    for (index, block) in doc.blocks().iter().enumerate() {
        let Block::Paragraph(paragraph) = block else {
            return None;
        };
        let mut pieces = Vec::new();
        for inline in paragraph.inlines() {
            let (_, _, span, mut text) = runs.next()?;
            let mut from = span.unit_start();
            let end = span.unit_end();
            let reading = match inline {
                Inline::Ruby(ruby) => {
                    let group = groups.next()?;
                    if !group.binds(ruby) || !plain_ruby_reading(&resolver, group.reading) {
                        return None;
                    }
                    Some(ruby.annotation_text())
                }
                Inline::Text(_) => None,
                Inline::Unknown(_) => return None,
            };
            while from < end {
                // Use the same physical style boundaries as the saved rows.
                // Ruby paints as one fragment and must resolve as a whole.
                let mut to = style_end(bytes, from, end, &mut styles).ok()?;
                if reading.is_some() {
                    while to < end {
                        to = style_end(bytes, to, end, &mut styles).ok()?;
                    }
                }
                let range = text_source_span_from_document_text_units(from, to);
                let size = document_text_font_size(&resolver, &range, Some(font))?.px;
                let scale = document_text_character_style(doc, &resolver, &range).font_scale();
                let len = if to == end {
                    text.len()
                } else {
                    let mut units = from;
                    text.char_indices().find_map(|(i, c)| {
                        let start = units;
                        units += c.len_utf16();
                        (start == to).then_some(i)
                    })?
                };
                let (part, rest) = text.split_at(len);
                pieces.push(Piece {
                    text: part,
                    reading,
                    size,
                    scale,
                });
                text = rest;
                from = to;
            }
        }

        let mut chars = paragraph.visible_text_fragments().flat_map(str::chars);
        let mut start = 0;
        let breaks = forced.get(&index).map_or(&[][..], Vec::as_slice);
        new_page = wrap_paragraph(
            &pieces,
            layout,
            font,
            breaks,
            new_page,
            |end, height, first, continues| {
                let (page, top) = cursor.place(height, first, true)?;
                shape.pages = page + 1;
                shape.lines += 1;
                if let Some(pages) = output.as_deref_mut() {
                    if page == pages.len() {
                        pages.push(Vec::new());
                    }
                    let text = chars.by_ref().take(end - start).collect();
                    let mut line = PageTextLine::new(text, Some(index), start, end);
                    line.indexed_top_mm100 = Some(top);
                    line.fullwidth_row_continues = continues;
                    pages[page].push(line);
                }
                start = end;
                Some(())
            },
        )?;
    }
    (groups.next().is_none() && shape.lines > 0).then_some(shape)
}

// Emit end offsets, row height, page starts and optional grid continuation.
// A hard break ends justification even if the paragraph resumes on the next page.
fn wrap_paragraph(
    pieces: &[Piece<'_>],
    layout: PageLayout,
    font: f32,
    forced: &[usize],
    mut new_page: bool,
    mut emit: impl FnMut(usize, f32, bool, Option<bool>) -> Option<()>,
) -> Option<bool> {
    let grid = pieces.first().is_some_and(|first| {
        pieces
            .iter()
            .all(|p| p.size == first.size && p.scale == 1.0 && p.text.chars().all(grid_character))
    });
    let width = if grid {
        fullwidth_columns(layout, pieces[0].size) as f32
    } else {
        layout.body_width_px()
    };
    if width <= 0.0 {
        return None;
    }
    let mut wrap = LineWrap::measured(width);
    let mut breaks = forced.iter().copied().peekable();
    let mut offset = 0;
    let mut height = font;
    for piece in pieces {
        let advance = |c| if grid { 1.0 } else { piece.advance(c) };
        let mut push = |count: usize, amount: f32| {
            if breaks.next_if_eq(&offset).is_some() {
                if offset != 0 {
                    emit(offset, height, new_page, grid.then_some(false))?;
                }
                wrap = wrap.empty_line();
                new_page = true;
                height = font;
            }
            if wrap.reserve(count, f64::from(amount)) {
                emit(offset, height, new_page, grid.then_some(true))?;
                new_page = false;
                height = font;
            }
            offset += count;
            height = height.max(piece.size);
            Some(())
        };
        if let Some(reading) = piece.reading {
            let base = piece.text.chars().map(advance).sum::<f32>();
            // A long reading alone never splits a base that fits. The
            // painter can fit it to the available width on its own row.
            if base <= width + 0.0001 {
                let em = if grid { 1.0 } else { piece.size };
                push(piece.text.chars().count(), ruby_width(base, reading, em))?;
                continue;
            }
        }
        // Oversized bases use the same scalar boundaries as ordinary
        // text. Fragment projection slices the reading at those offsets.
        for c in piece.text.chars() {
            push(1, advance(c))?;
        }
    }
    emit(offset, height, new_page, grid.then_some(false))?;
    let ends_page = breaks.next_if_eq(&offset).is_some();
    breaks.next().is_none().then_some(ends_page)
}
