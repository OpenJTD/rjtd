use super::*;
use crate::*;

// Conservative fallback advances in em. Latin glyphs in proportional
// substitutes can occupy a full cell even though ASCII counts as one column.
pub(super) fn fallback_advance_em(c: char) -> f64 {
    match c {
        '\t' => APP_TAB_COLUMNS as f64,
        'W' | 'M' | 'w' | 'm' | '@' | '%' | '&' => 1.1,
        ' ' | 'i' | 'l' | 'I' | '.' | ',' | ':' => 0.5,
        'A'..='Z' => 0.85,
        _ if c.is_ascii() => 0.75,
        _ => 1.0,
    }
}

/// A checked body can use measured advances alone. The generic fallback
/// retains its display-column limit and optional proportional width guard.
#[derive(Clone, Copy)]
pub(crate) struct LineWrap {
    max_columns: usize,
    max_width: Option<f64>,
    columns: usize,
    width: f64,
}

impl LineWrap {
    pub(crate) fn grid(max_columns: usize) -> Self {
        Self {
            max_columns,
            max_width: None,
            columns: 0,
            width: 0.0,
        }
    }

    pub(crate) fn measured(width: f32) -> Self {
        Self {
            max_width: Some(f64::from(width)),
            ..Self::grid(usize::MAX)
        }
    }

    pub(crate) fn for_document(doc: &Document, layout: PageLayout, mode: WritingMode) -> Self {
        let mut wrap = Self::grid(layout.wrap_columns(mode));
        if !mode.is_vertical()
            && doc.document_text_flow().is_some()
            && doc.table_candidates().is_empty()
            && doc.page_marks().is_empty()
            && !doc.raw_streams().iter().any(|s| s.name() == "/LineMark")
        {
            let font = document_default_font_size_px(doc).unwrap_or(APP_FONT_SIZE_PX);
            wrap.max_width = Some(f64::from(layout.body_width_px() / font));
        }
        wrap
    }

    pub(crate) fn for_source_line(
        self,
        row: Option<(usize, RecordedSlot)>,
        index: usize,
        breaks: &[usize],
    ) -> (Self, Option<RecordedSlot>) {
        if let Some((source, slot)) = row
            && source == index
            && breaks.is_empty()
        {
            (Self::grid(usize::MAX), Some(slot))
        } else {
            (self, None)
        }
    }

    // Measure the base with the same column and font limits used for text.
    // A base wider than an empty line keeps the scalar wrapping path.
    fn move_base(&self, base: &str) -> bool {
        let fits = |mut line: Self| !base.chars().any(|c| line.break_before(c));
        self.columns != 0 && !fits(*self) && fits(self.empty_line())
    }

    pub(crate) fn empty_line(self) -> Self {
        Self {
            columns: 0,
            width: 0.0,
            ..self
        }
    }

    /// Both resource preflight and line construction consume these breaks.
    pub(crate) fn paragraph_chars<'a>(
        mut self,
        paragraph: &'a Paragraph,
        page_breaks: &'a [usize],
    ) -> impl Iterator<Item = (char, bool)> + 'a {
        paragraph
            .inlines()
            .iter()
            .flat_map(|inline| {
                let (text, ruby) = match inline {
                    Inline::Text(run) => (run.text(), false),
                    Inline::Ruby(group) => (group.base_text(), true),
                    Inline::Unknown(_) => ("", false),
                };
                text.chars()
                    .enumerate()
                    .map(move |(i, c)| (c, (ruby && i == 0).then_some(text)))
            })
            .enumerate()
            .map(move |(offset, (c, base))| {
                // The splitter emits the page break. Reset the measure even
                // when the first character on the new page is ordinary text.
                let hard = page_breaks.binary_search(&offset).is_ok();
                let moved = !hard && base.is_some_and(|text| self.move_base(text));
                if hard || moved {
                    self = self.empty_line();
                }
                let wrap = self.break_before(c);
                (c, moved || wrap)
            })
    }

    fn break_before(&mut self, c: char) -> bool {
        let columns = display_column_width(c);
        let em = self.max_width.map_or(0.0, |_| fallback_advance_em(c));
        self.reserve(columns, em)
    }

    pub(crate) fn reserve(&mut self, columns: usize, advance: f64) -> bool {
        let wrap = self.columns > 0
            && (self.columns + columns > self.max_columns
                || self
                    .max_width
                    .is_some_and(|limit| advance > 0.0 && self.width + advance > limit + 0.0001));
        if wrap {
            self.columns = 0;
            self.width = 0.0;
        }
        self.columns += columns;
        self.width += advance;
        wrap
    }
}

pub(crate) fn paginate_document_text(
    document: &Document,
    layout: PageLayout,
    writing_mode: WritingMode,
) -> Vec<Vec<PageTextLine>> {
    if let Some(plan) = native_page_line_plan(document, layout, writing_mode) {
        return native_pages_from_plan(document, &plan);
    }
    let mut reflow = Vec::new();
    if horizontal_reflow(document, layout, writing_mode, Some(&mut reflow)).is_some() {
        return reflow;
    }
    let wrap = LineWrap::for_document(document, layout, writing_mode);
    let saved = classic_paragraph(document, layout, writing_mode);
    let lines_per_page = layout.lines_per_page(writing_mode);
    let forced_breaks = projected_page_breaks(document);
    let mut pages = Vec::new();
    let mut current_page = Vec::new();
    let mut paragraph_index = 0usize;

    for block in document.blocks() {
        match block {
            Block::Paragraph(paragraph) => {
                let paragraph_breaks = forced_breaks
                    .get(&paragraph_index)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let (wrap, slot) = wrap.for_source_line(saved, paragraph_index, paragraph_breaks);
                let wrapped = collect_lines(
                    wrap.paragraph_chars(paragraph, paragraph_breaks),
                    paragraph_index,
                );
                let has_text = !wrapped.is_empty();
                let mut forced_at_paragraph_end = false;
                if wrapped.is_empty() {
                    push_paginated_line(
                        &mut pages,
                        &mut current_page,
                        PageTextLine::new(String::new(), Some(paragraph_index), 0, 0),
                        lines_per_page,
                    );
                    if paragraph_breaks.contains(&0) {
                        force_page_break(&mut pages, &mut current_page);
                        forced_at_paragraph_end = true;
                    }
                } else {
                    for line in wrapped {
                        let segments = split_line_at_page_breaks(line, paragraph_breaks);
                        for mut segment in segments {
                            segment.line.recorded_slot = slot;
                            push_paginated_line(
                                &mut pages,
                                &mut current_page,
                                segment.line,
                                lines_per_page,
                            );
                            if segment.break_after {
                                force_page_break(&mut pages, &mut current_page);
                                forced_at_paragraph_end = true;
                            } else {
                                forced_at_paragraph_end = false;
                            }
                        }
                    }
                }
                if has_text && !forced_at_paragraph_end && !writing_mode.is_vertical() {
                    push_paginated_line(
                        &mut pages,
                        &mut current_page,
                        PageTextLine::new(String::new(), None, 0, 0),
                        lines_per_page,
                    );
                }
                paragraph_index += 1;
            }
            Block::Unknown(_) => {
                push_paginated_line(
                    &mut pages,
                    &mut current_page,
                    PageTextLine::new("[UnknownBlock preserved by rjtd]".to_string(), None, 0, 0),
                    lines_per_page,
                );
                push_paginated_line(
                    &mut pages,
                    &mut current_page,
                    PageTextLine::new(String::new(), None, 0, 0),
                    lines_per_page,
                );
            }
        }
    }

    while current_page
        .last()
        .is_some_and(|line| line.text().is_empty() && line.paragraph_index().is_none())
    {
        current_page.pop();
    }

    if !current_page.is_empty() {
        pages.push(current_page);
    }

    if pages.is_empty() {
        if !document.raw_streams().is_empty() {
            let raw_streams = document
                .raw_streams()
                .iter()
                .map(|stream| stream.name())
                .collect::<Vec<_>>()
                .join(", ");
            return vec![vec![PageTextLine::new(
                format!("[rjtd] No extractable text. Preserved raw streams: {raw_streams}"),
                None,
                0,
                0,
            )]];
        }
        return vec![Vec::new()];
    }

    pages
}

pub(crate) fn blank_page_text_line() -> PageTextLine {
    PageTextLine::new(String::new(), None, 0, 0)
}

pub(crate) fn split_page_text_line_by_display_columns(
    line: PageTextLine,
    max_columns: usize,
) -> Vec<PageTextLine> {
    let mut lines = Vec::new();
    let mut text = String::new();
    let mut width = 0usize;
    let mut line_start = line.char_start();
    let mut char_offset = line.char_start();

    for character in line.text().chars() {
        let char_width = display_column_width(character);
        if width > 0 && width + char_width > max_columns {
            lines.push(PageTextLine::new(
                std::mem::take(&mut text),
                line.paragraph_index(),
                line_start,
                char_offset,
            ));
            width = 0;
            line_start = char_offset;
        }
        text.push(character);
        width += char_width;
        char_offset += 1;
    }

    if !text.is_empty() {
        lines.push(PageTextLine::new(
            text,
            line.paragraph_index(),
            line_start,
            char_offset,
        ));
    }

    lines
}

pub(crate) fn vertical_page_text_placement(
    layout: PageLayout,
    lines: &[PageTextLine],
) -> VerticalPageTextPlacement {
    if is_ginga_colophon_page(lines) {
        return VerticalPageTextPlacement {
            x_shift_px: -(APP_LINE_HEIGHT_PX * GINGA_COLOPHON_X_SHIFT_COLUMNS),
            y_start_px: (layout.height_px() * GINGA_COLOPHON_TOP_RATIO).max(layout.margin_px()),
        };
    }

    VerticalPageTextPlacement {
        x_shift_px: 0.0,
        y_start_px: layout.margin_px(),
    }
}

pub(crate) fn document_paragraph_texts(document: &Document) -> Vec<(usize, String)> {
    let mut paragraph_index = 0usize;
    let mut paragraphs = Vec::new();
    for block in document.blocks() {
        if let Block::Paragraph(paragraph) = block {
            paragraphs.push((paragraph_index, paragraph_text(paragraph)));
            paragraph_index += 1;
        }
    }
    paragraphs
}

pub(crate) fn document_auto_text_title(document: &Document) -> Option<&str> {
    document
        .auto_texts()
        .iter()
        .map(DocumentAutoText::text)
        .map(str::trim)
        .find(|text| !text.is_empty())
}

pub(crate) fn page_has_exact_text_line(lines: &[PageTextLine], text: &str) -> bool {
    lines.iter().any(|line| line.text().trim() == text)
}

pub(crate) fn wrap_paragraphs_as_single_page(
    paragraphs: &[(usize, String)],
    wrap_columns: usize,
    writing_mode: WritingMode,
) -> Vec<PageTextLine> {
    let mut lines = Vec::new();
    for (paragraph_index, text) in paragraphs {
        lines.extend(wrap_text_line(
            text,
            *paragraph_index,
            LineWrap::grid(wrap_columns),
        ));
        if !writing_mode.is_vertical() {
            lines.push(PageTextLine::new(String::new(), None, 0, 0));
        }
    }
    trim_trailing_projection_blank_lines(&mut lines);
    lines
}

pub(crate) fn paginate_selected_paragraphs(
    paragraphs: &[(usize, String)],
    layout: PageLayout,
    writing_mode: WritingMode,
    forced_breaks: &BTreeMap<usize, Vec<usize>>,
) -> Vec<Vec<PageTextLine>> {
    let wrap_columns = layout.wrap_columns(writing_mode);
    let lines_per_page = layout.lines_per_page(writing_mode);
    let mut pages = Vec::new();
    let mut current_page = Vec::new();

    for (paragraph_index, text) in paragraphs {
        let paragraph_breaks = forced_breaks
            .get(paragraph_index)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let wrapped = wrap_text_line(text, *paragraph_index, LineWrap::grid(wrap_columns));
        let mut forced_at_paragraph_end = false;
        if wrapped.is_empty() {
            push_paginated_line(
                &mut pages,
                &mut current_page,
                PageTextLine::new(String::new(), Some(*paragraph_index), 0, 0),
                lines_per_page,
            );
            if paragraph_breaks.contains(&0) {
                force_page_break(&mut pages, &mut current_page);
                forced_at_paragraph_end = true;
            }
        } else {
            for line in wrapped {
                let segments = split_line_at_page_breaks(line, paragraph_breaks);
                for segment in segments {
                    push_paginated_line(
                        &mut pages,
                        &mut current_page,
                        segment.line,
                        lines_per_page,
                    );
                    if segment.break_after {
                        force_page_break(&mut pages, &mut current_page);
                        forced_at_paragraph_end = true;
                    } else {
                        forced_at_paragraph_end = false;
                    }
                }
            }
        }
        if !text.is_empty() && !forced_at_paragraph_end && !writing_mode.is_vertical() {
            push_paginated_line(
                &mut pages,
                &mut current_page,
                PageTextLine::new(String::new(), None, 0, 0),
                lines_per_page,
            );
        }
    }

    trim_trailing_projection_blank_lines(&mut current_page);
    if !current_page.is_empty() {
        pages.push(current_page);
    }

    pages
}

pub(crate) fn wrap_text_line(
    text: &str,
    paragraph_index: usize,
    mut wrap: LineWrap,
) -> Vec<PageTextLine> {
    collect_lines(
        text.chars().map(|c| (c, wrap.break_before(c))),
        paragraph_index,
    )
}

fn collect_lines(
    chars: impl Iterator<Item = (char, bool)>,
    paragraph_index: usize,
) -> Vec<PageTextLine> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut line_start = 0usize;
    let mut char_offset = 0usize;

    for (character, wrap) in chars {
        if wrap {
            lines.push(PageTextLine::new(
                std::mem::take(&mut line),
                Some(paragraph_index),
                line_start,
                char_offset,
            ));
            line_start = char_offset;
        }
        line.push(character);
        char_offset += 1;
    }

    if !line.is_empty() {
        lines.push(PageTextLine::new(
            line,
            Some(paragraph_index),
            line_start,
            char_offset,
        ));
    }

    lines
}

pub(crate) fn text_display_column_width(text: &str) -> usize {
    text.chars().map(display_column_width).sum()
}

pub(crate) fn nearest_text_line(
    lines: &[PageTextLine],
    target_index: usize,
) -> Option<(usize, &PageTextLine)> {
    if lines.is_empty() {
        return None;
    }

    let target_index = target_index.min(lines.len() - 1);
    if lines[target_index].paragraph_index().is_some() {
        return Some((target_index, &lines[target_index]));
    }

    for distance in 1..lines.len() {
        if let Some(index) = target_index.checked_sub(distance)
            && lines[index].paragraph_index().is_some()
        {
            return Some((index, &lines[index]));
        }

        let index = target_index + distance;
        if index < lines.len() && lines[index].paragraph_index().is_some() {
            return Some((index, &lines[index]));
        }
    }

    None
}

pub(crate) fn paragraph_line_index(
    lines: &[(usize, usize, &PageTextLine)],
    char_offset: usize,
) -> usize {
    let mut last_index = 0usize;

    for (index, (_, _, line)) in lines.iter().enumerate() {
        last_index = index;
        if char_offset <= line.char_end() {
            return index;
        }
    }

    last_index
}

pub(crate) fn text_location_index(
    locations: &[(usize, usize, &PageTextLine)],
    paragraph_index: usize,
    char_offset: usize,
) -> Result<usize> {
    let mut last_index = None;

    for (index, (_, _, line)) in locations.iter().enumerate() {
        if line.paragraph_index() != Some(paragraph_index) {
            continue;
        }

        last_index = Some(index);
        if line.contains_caret(char_offset) {
            return Ok(index);
        }
    }

    last_index.ok_or_else(|| {
        rjtd_core::Error::InvalidData(format!("paragraph {paragraph_index} out of range"))
    })
}
