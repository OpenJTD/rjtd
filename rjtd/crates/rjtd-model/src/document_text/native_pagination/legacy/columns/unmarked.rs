//! Vertical books with no saved page or line arrays. The repeated paragraph
//! pitch takes precedence over the nominal view grid. Contents entries are
//! independent checks on the result and never cause page breaks.
use super::*;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Body,
    Heading,
    Contents,
    Spacer,
    Note,
}

struct Row {
    units: Range<usize>,
    paragraph: Option<usize>,
    kind: Kind,
    end: u16,
}

struct Grid {
    right: u32,
    top: u32,
    font: u16,
    pitch: u32,
    columns: usize,
}

impl Grid {
    fn read(doc: &Document, half_cells: usize, pitch: u16) -> Option<Self> {
        let (width, height) = doc.page_size_mm100_candidate()?;
        let margins = document_view_style_payload(doc, 0x1002)?;
        let [left, right, top, bottom] = page_margins_mm100_at(margins, 2)?.map(u32::from);
        let font = doc.default_font_size_mm100_candidate()?;
        let em = u32::from(font);
        let pitch = u32::from(pitch);
        let available = width.checked_sub(left + right + em)?;
        if font == 0
            || pitch < em
            || half_cells as u32 * em > height.checked_sub(top + bottom)?.checked_mul(2)?
        {
            return None;
        }
        let columns = 1 + (available / pitch) as usize;
        (2..=512).contains(&columns).then_some(Self {
            right: width - right,
            top,
            font,
            pitch,
            columns,
        })
    }

    fn column(&self, row: &Row, chars: Range<usize>, index: usize) -> Option<Column> {
        (index < self.columns).then(|| Column {
            paragraph: row.paragraph,
            chars,
            toc: None,
            position: Some(RecordedColumn {
                record: None,
                right: self.right - index as u32 * self.pitch,
                top: self.top,
                font: self.font,
                cell: None,
            }),
        })
    }
}

fn row_kind(header: &DocumentTextFlowEvent, pitch: &mut Option<u16>) -> Option<Kind> {
    let words = header.verified_row_words()?;
    let fields = words.get(4..words.len().checked_sub(6)?)?;
    if fields == [0, 1, 0x13] {
        return Some(Kind::Contents);
    }
    let [0x20, 4, 8, a, 8, b, tail @ ..] = fields else {
        return None;
    };
    if a != b || *pitch.get_or_insert(*a) != *a {
        return None;
    }
    Some(match tail {
        [] => Kind::Body,
        [0x2e, 1, 1] => Kind::Heading,
        [0x24, 1, 0] => Kind::Note,
        [0x22, 2, 0x8000, 0, 0x23, 2, 0x8000, 0] => Kind::Spacer,
        _ => return None,
    })
}

fn terminator(flow: &DocumentTextFlow, units: Range<usize>) -> Option<u16> {
    let mut ends = flow
        .events_overlapping(units)
        .filter_map(|e| match e.kind() {
            DocumentTextFlowKind::Control if matches!(e.code(), Some(11 | 12)) => e.code(),
            DocumentTextFlowKind::Text if e.text().ends_with('\n') => Some(10),
            _ => None,
        });
    let end = ends.next()?;
    ends.next().is_none().then_some(end)
}

fn sections(
    flow: &DocumentTextFlow,
    runs: &[NativeSourceTextRun<'_>],
    paragraphs: &[(usize, String)],
) -> Option<(Vec<Vec<Row>>, u16)> {
    // Two separate title sections, an enclosed contents block, the body and
    // a final note. Require both sides of each boundary in source order.
    let mut expected = [
        [0x10, 1, 0, 1],
        [0x10, 0, 0, 1],
        [0x30, 0, 0, 0],
        [0x31, 0, 0, 0],
        [0x10, 1, 0, 1],
        [0x10, 0, 0, 1],
        [0, 1, 0, 0],
        [1, 0, 0, 0],
    ]
    .into_iter();
    let mut groups = Vec::<Vec<Row>>::new();
    let mut headers = flow
        .events()
        .iter()
        .filter(|e| matches!(e.record_class(), Some(16 | 32)))
        .peekable();
    let mut pitch = None;
    let mut next = 0;
    while let Some(h) = headers.next() {
        let stop = headers
            .peek()
            .map_or(flow.source_span().unit_end(), |e| e.unit_start());
        let units = h.unit_start()..stop;
        let end = terminator(flow, units.clone())?;
        let (paragraph, chars) = source_char_range(units.clone(), runs)?;
        if h.record_class() == Some(32) {
            let [28, 32, 12, 0, a, b, c, d, 12, 0, 32, 31] = h.raw_words() else {
                return None;
            };
            if [*a, *b, *c, *d] != expected.next()? || end != 10 || paragraph.is_some() {
                return None;
            }
            groups.push(Vec::new());
            continue;
        }
        let kind = row_kind(h, &mut pitch)?;
        if let Some(p) = paragraph {
            if p != next || chars != (0..paragraphs.get(p)?.1.chars().count()) {
                return None;
            }
            next += 1;
        }
        groups.last_mut()?.push(Row {
            units,
            paragraph,
            kind,
            end,
        });
    }
    if next != paragraphs.len() || expected.next().is_some() {
        return None;
    }
    Some((groups, pitch?))
}

// The observed punctuation may hang by one cell. Keep an opening quote
// with the following text. All returned offsets are model character offsets.
fn wrap(text: &str, width: usize) -> Vec<Range<usize>> {
    if text.is_empty() {
        return std::iter::once(0..0).collect();
    }
    let chars: Vec<_> = text.chars().collect();
    let mut lines = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let mut end = start;
        let mut used = 0;
        while let Some(&c) = chars.get(end) {
            used += display_column_width(c);
            if used > width && end > start {
                if matches!(c, '、' | '。' | '」' | '』') {
                    end += 1;
                }
                break;
            }
            end += 1;
        }
        if end < chars.len() && end > start + 1 && matches!(chars[end - 1], '「' | '『') {
            end -= 1;
        }
        lines.push(start..end);
        start = end;
    }
    lines
}

pub(super) fn project(
    doc: &Document,
    flow: &DocumentTextFlow,
    runs: &[NativeSourceTextRun<'_>],
    half_cells: usize,
) -> Option<ColumnPages> {
    let entries = doc.toc_entries();
    if raw_stream_bytes(doc, "/PageMark").is_some()
        || raw_stream_bytes(doc, "/PaperMark").is_some()
        || entries.is_empty()
    {
        return None;
    }
    let paragraphs = document_paragraph_texts(doc);
    let (groups, pitch) = sections(flow, runs, &paragraphs)?;
    let grid = Grid::read(doc, half_cells, pitch)?;
    let [first, before, toc, after, second, body, notes, empty] = groups.as_slice() else {
        return None;
    };
    let ([cover], [blank, indent, heading, pad, gap], [stop], [verso, title]) = (
        first.as_slice(),
        before.as_slice(),
        after.as_slice(),
        second.as_slice(),
    ) else {
        return None;
    };
    if !empty.is_empty()
        || toc.len() != entries.len()
        || ![cover, heading, title]
            .iter()
            .all(|r| r.kind == Kind::Body && r.paragraph.is_some())
        || ![blank, indent, verso]
            .iter()
            .all(|r| r.kind == Kind::Body && r.paragraph.is_none())
        || ![pad, gap, stop]
            .iter()
            .all(|r| r.kind == Kind::Spacer && r.paragraph.is_none())
        || ![cover, stop, verso].iter().all(|r| r.end == 12)
        || ![blank, indent, heading, pad, gap, title]
            .iter()
            .all(|r| r.end == 10)
        || body.last()?.end != 12
        || notes.is_empty()
    {
        return None;
    }
    let text = |r: &Row| r.paragraph.map_or("", |p| paragraphs[p].1.as_str());
    let whole = |r: &Row, i| {
        let s = text(r);
        if text_display_column_width(s) > half_cells {
            return None;
        }
        grid.column(r, 0..s.chars().count(), i)
    };
    let mut contents = Vec::new();
    for row in [indent, heading, pad, gap] {
        contents.push(whole(row, contents.len())?);
    }
    for (i, (row, entry)) in toc.iter().zip(entries).enumerate() {
        if row.kind != Kind::Contents
            || row.end != 10
            || entry.title().is_empty()
            || entry.source_span().unit_start() < row.units.start
            || entry.source_span().unit_end() > row.units.end
            || !entry.matches_title_text(text(row))
            || text_display_column_width(entry.title())
                + 8
                + text_display_column_width(entry.page_label())
                > half_cells
        {
            return None;
        }
        let mut col = whole(row, contents.len())?;
        col.toc = Some(i);
        contents.push(col);
    }
    // The two single-column title pages face the recto, as in the saved
    // variants. The final contents spacer carries a break without any ink.
    let center = grid.columns / 2;
    let mut pages = vec![
        vec![whole(cover, center)?],
        vec![whole(blank, 0)?],
        contents,
        vec![whole(verso, 0)?],
        vec![whole(title, center)?],
    ];
    let mut page = Vec::new();
    let mut labels = entries.iter();
    for row in body {
        if !matches!(row.kind, Kind::Body | Kind::Heading) || row.end == 11 {
            return None;
        }
        for chars in wrap(text(row), half_cells) {
            if page.len() == grid.columns {
                pages.push(std::mem::take(&mut page));
            }
            if row.kind == Kind::Heading {
                let label = labels.next()?;
                if text(row) != label.title()
                    || chars.start != 0
                    || label.page_label().parse::<usize>().ok()? != pages.len() + 1
                {
                    return None;
                }
            }
            page.push(grid.column(row, chars, page.len())?);
        }
        if row.end == 12 {
            pages.push(std::mem::take(&mut page));
        }
    }
    if labels.next().is_some() || !page.is_empty() {
        return None;
    }
    for (i, row) in notes.iter().enumerate() {
        if row.kind != Kind::Note || row.end == 12 {
            return None;
        }
        if row.end == 11 {
            if i != 1 || row.paragraph.is_some() {
                return None;
            }
            continue;
        }
        for chars in wrap(text(row), half_cells) {
            page.push(grid.column(row, chars, page.len())?);
        }
    }
    pages.push(page);
    if doc
        .metadata()
        .saved_logical_page_count_candidate()
        .is_some_and(|n| n as usize != pages.len())
    {
        return None;
    }
    Some(ColumnPages {
        pages,
        grid: half_cells,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_reflow_keeps_empty_rows_and_moves_only_boundary_quotes() {
        let blank = wrap("", 4);
        assert_eq!(blank.len(), 1);
        assert_eq!(blank[0], 0..0);
        assert_eq!(wrap("猫犬。羊", 4), [0..3, 3..4]);
        assert_eq!(wrap("猫犬」』羊", 4), [0..3, 3..5]);
        assert_eq!(wrap("猫「羊」", 4), [0..1, 1..4]);
        assert_eq!(wrap("猫犬『", 4), [0..2, 2..3]);
        assert_eq!(wrap("🐈aB語", 4), [0..3, 3..4]);
        assert_eq!(wrap("「「「犬", 2), [0..1, 1..2, 2..3, 3..4]);
    }
}
