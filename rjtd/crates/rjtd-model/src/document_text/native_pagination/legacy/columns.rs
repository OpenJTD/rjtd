//! Older vertical books store one LineMark record per column. A trailing
//! page-shaped record and unused capacity do not identify printed pages.
mod geometry;
mod manuscript;
mod unmarked;
use super::super::source::{native_page_source_line_range, source_char_range};
use super::*;
use geometry::Geometry;
pub(crate) use geometry::RecordedColumn;
use rjtd_core::layout_mark::line_mark::{BASE_UNIT, LineMarkDeltas};

pub(crate) struct ColumnPages {
    pub(super) pages: Vec<Vec<Column>>,
    grid: usize,
}

pub(super) struct Column {
    paragraph: Option<usize>,
    chars: std::ops::Range<usize>,
    toc: Option<usize>,
    position: Option<RecordedColumn>,
}

impl ColumnPages {
    pub(super) fn apply(self, core: &mut DocumentCore) {
        core.clear_recorded_layout();
        let paragraphs = document_paragraph_texts(&core.document);
        let entries = core.document.toc_entries();
        let resolver = document_text_style_resolver(&core.document);
        let default_font_size = document_default_font_size_px(&core.document);
        let height = core.page_layout.height_px();
        core.pages = self
            .pages
            .into_iter()
            .enumerate()
            .map(|(index, page)| {
                page.into_iter()
                    .map(|column| {
                        let r = column.chars;
                        let Some(i) = column.paragraph else {
                            let mut line = blank_page_text_line();
                            line.recorded_column = column.position;
                            return line;
                        };
                        let (text, end) = if let Some(toc) = column.toc {
                            let entry = &entries[toc];
                            (
                                toc_leader_line(entry.title(), entry.page_label(), self.grid),
                                r.start + entry.title().chars().count(),
                            )
                        } else {
                            (text_by_char_range(&paragraphs[i].1, r.start, r.end), r.end)
                        };
                        let mut line = PageTextLine::new(text, Some(i), r.start, end);
                        if let Some(mut pos) = column.position {
                            let fragments = page_text_line_style_fragments(
                                &core.document,
                                &line,
                                resolver.as_ref(),
                            );
                            let size = text_line_font_size(
                                resolver.as_ref(),
                                &fragments,
                                default_font_size,
                            );
                            pos.fit(
                                &line,
                                height,
                                is_centered_ginga_title_page(index + 1, &line),
                                size,
                            );
                            line.recorded_column = Some(pos);
                        }
                        line
                    })
                    .collect()
            })
            .collect();
    }
}

pub(super) fn project(doc: &Document) -> Option<ColumnPages> {
    let line = raw_stream_bytes(doc, "/LineMark");
    if let Some(line) = line {
        match read_be16_at(line, 0)? {
            0x0909 => return manuscript::project(doc, line),
            0x0914 => {}
            _ => return None,
        }
    }
    let view = document_view_style_payload(doc, 0x1001)?;
    let margins = document_view_style_payload(doc, 0x1002)?;
    let grid = document_view_style_payload(doc, 0x100b)?;
    let size = doc.page_size_mm100_candidate()?;
    if size.0 >= size.1
        || view.len() != 266
        || page_size_mm100_from_encoded_shift8(read_be32_at(view, 2)?, read_be32_at(view, 6)?)?
            != size
        || margins.len() != 35
        || margins[..2] != [0, 0xf8]
        || margins[12..14] != [0x50, 1]
        || !matches!(grid, [0xc3, 1, _, _, 1, 0, _, 0, 4, 0, 0, 0, 8])
    {
        return None;
    }
    let grid = usize::from(read_be16_at(grid, 5)?);
    if !(2..=512).contains(&grid) {
        return None;
    }
    let data = raw_stream_bytes(doc, "/DocumentText")?;
    let spans = rjtd_core::document_text::document_text_qlst_spans(data)?;
    let flow = doc.document_text_flow()?;
    // All materialized values must belong to a body extent. The diagnostic
    // scanner can still recover fragments from an unsupported split value.
    for span in spans.windows(2) {
        if flow
            .events_overlapping(span[0].unit_end()..span[1].unit_start())
            .any(|e| e.kind() != DocumentTextFlowKind::Opaque)
        {
            return None;
        }
    }
    let runs = source_runs(doc, true)?;
    if runs.is_empty() || !current_text(doc, &runs) {
        return None;
    }
    let Some(line) = line else {
        return unmarked::project(doc, flow, &runs, grid);
    };
    let units = spans
        .iter()
        .map(|s| s.unit_end() - s.unit_start())
        .sum::<usize>();
    let mut rows = columns(line, units)?;
    physical_rows(&mut rows, &spans)?;
    let mark = raw_stream_bytes(doc, "/PageMark")?;
    let paper = raw_stream_bytes(doc, "/PaperMark")?;
    let pages = partitions(&rows, mark, paper)?;
    let paragraphs = document_paragraph_texts(doc);
    let mut labels = doc.toc_entries().iter().enumerate().peekable();
    let mut output = Vec::with_capacity(pages.len());
    let geometry =
        Geometry::read(doc).filter(|_| section_numbers_agree(flow, &rows, &pages, mark).is_some());
    for (page_index, range) in pages.into_iter().enumerate() {
        let mut page = Vec::new();
        for row in &rows[range.clone()] {
            let last = read_be16_at(data, row.unit_end * 2 - 2)?;
            if (row.flag_word & 0x80 != 0) != (last == 0x0c)
                || flow
                    .events_overlapping(row.unit_end - 1..row.unit_end)
                    .any(|event| {
                        event.kind() != DocumentTextFlowKind::Text
                            && event.unit_end() > row.unit_end
                    })
            {
                return None;
            }
            let range = native_page_source_line_range(row, &runs)?;
            let entry = labels.next_if(|(_, e)| e.source_span().unit_end() <= row.unit_end);
            let toc = if let Some((index, entry)) = entry {
                if entry.source_span().unit_start() < row.unit_start {
                    return None;
                }
                let title = text_by_char_range(
                    &paragraphs.get(range.paragraph?)?.1,
                    range.start,
                    range.end,
                );
                // A two-digit cache can also be in the model as tate-chu-yoko.
                // Draw its field only once, outside the editable title range.
                if !entry.matches_title_text(&title) {
                    return None;
                }
                Some(index)
            } else {
                None
            };
            page.push(Column {
                paragraph: range.paragraph,
                chars: range.start..range.end,
                toc,
                position: None,
            });
        }
        let off = 12 + 84 * page_index;
        if let Some(positions) = geometry
            .as_ref()
            .and_then(|g| g.page(&mark[off..off + 84], &rows[range], &page))
        {
            for (c, pos) in page.iter_mut().zip(positions) {
                c.position = Some(pos);
            }
        }
        output.push(page);
    }
    if labels.next().is_some() {
        return None;
    }
    Some(ColumnPages {
        pages: output,
        grid,
    })
}

// A section can continue from the previous page. A closing marker at
// the end of this page changes only the next page's style.
fn section_numbers_agree(
    flow: &DocumentTextFlow,
    rows: &[ShanaiLanLineMarkInterval],
    pages: &[std::ops::Range<usize>],
    mark: &[u8],
) -> Option<()> {
    let mut active = 0;
    for (index, range) in pages.iter().enumerate() {
        let number = read_be16_at(mark, 12 + 84 * index + 6)? >> 8;
        let mut toc = false;
        for row in &rows[range.clone()] {
            if row.flag_word & 8 == 0 {
                if active != number {
                    return None;
                }
                continue;
            }
            let mut events = flow.events_overlapping(row.unit_start..row.unit_end);
            let marker = events.next()?;
            if marker.unit_start() != row.unit_start
                || marker.unit_end() + 1 != row.unit_end
                || marker.record_class() != Some(0x20)
            {
                return None;
            }
            if let Some(id) = section_style_number(marker) {
                active = id;
            } else {
                match marker.raw_words() {
                    [0x1c, 0x20, 12, 0, 0x30, 0, 0, 0, 12, 0, 0x20, 0x1f] if !toc => toc = true,
                    [0x1c, 0x20, 12, 0, 0x31, 0, 0, 0, 12, 0, 0x20, 0x1f] if toc => toc = false,
                    _ => return None,
                }
            }
        }
        if toc {
            return None;
        }
    }
    (active == 0).then_some(())
}

fn current_text(doc: &Document, runs: &[NativeSourceTextRun<'_>]) -> bool {
    let Some(flow) = doc.document_text_flow() else {
        return false;
    };
    let numbers = doc.tatechuyoko_candidates();
    let mut numbers = numbers.iter().peekable();
    flow.events()
        .iter()
        .filter(|e| match e.kind() {
            DocumentTextFlowKind::Text | DocumentTextFlowKind::Inline => true,
            DocumentTextFlowKind::SkippedInline => numbers
                .next_if(|n| n.value_span().unit_start() == e.unit_start() + 1)
                .is_some(),
            _ => false,
        })
        .flat_map(|e| e.text().chars())
        .filter(|c| *c != '\n')
        .eq(runs.iter().flat_map(|r| r.3.chars()))
}

fn columns(line: &[u8], units: usize) -> Option<Vec<ShanaiLanLineMarkInterval>> {
    let deltas = LineMarkDeltas::new(line);
    let count = deltas.complete_count()?;
    let (reset, flag) = deltas.record(count.checked_sub(1)?)?;
    if reset >= 0 || flag != 2 || usize::from(read_be16_at(line, 16)?) + 1 != count {
        return None;
    }
    let mut rows: Vec<_> = deltas.intervals().collect();
    let sentinel = rows.pop()?;
    if rows.len() + 2 != count
        || sentinel.delta() != 1
        || sentinel.flag_word != 3
        || sentinel.unit_start != BASE_UNIT.checked_add(units)?
        || rows.first()?.flag_word & 1 == 0
        || rows
            .iter()
            .any(|r| !matches!(r.flag_word, 0..=3 | 0xa | 0xb | 0x80..=0x83 | 0x1000..=0x1003))
    {
        return None;
    }
    Some(rows)
}

fn partitions(
    rows: &[ShanaiLanLineMarkInterval],
    mark: &[u8],
    paper: &[u8],
) -> Option<Vec<std::ops::Range<usize>>> {
    let capacity = read_be32_at(mark, 0)?;
    if capacity != read_be32_at(paper, 0)?
        || read_be32_at(mark, 4)? != 16
        || read_be32_at(paper, 4)? != 12
        || read_be32_at(mark, 8)?.checked_add(1)? != capacity
        || read_be32_at(paper, 8)?.checked_add(1)? != capacity
    {
        return None;
    }
    let mut pages = Vec::new();
    let mut from = 0;
    while from < rows.len() {
        let page = pages.len();
        let offset = 12 + 84 * page;
        let m = mark.get(offset..offset + 84)?;
        let p = paper.get(12 + 8 * page..20 + 8 * page)?;
        let end = usize::try_from(read_be32_at(m, 12)?).ok()?.checked_add(1)?;
        if end <= from
            || page >= capacity as usize
            || read_be32_at(m, 0)? as usize != page
            || read_be32_at(p, 0)? as usize != page
            || !matches!(read_be32_at(m, 4)?, 0x10000 | 0x10100 | 0x50100 | 0x50200)
            || !matches!(read_be32_at(p, 4)?, 0x10000 | 0x10010 | 0x10011)
            || read_be32_at(m, 8)? as usize != from
            || rows
                .get(from..end)?
                .iter()
                .enumerate()
                .any(|(i, r)| (r.flag_word & 1 != 0) != (i == 0))
        {
            return None;
        }
        pages.push(from..end);
        from = end;
    }
    // In the observed fixed84 profile, the next mark starts at the
    // sentinel. Its nominal line capacity may extend beyond the body.
    let tail = 12 + 84 * pages.len();
    if read_be32_at(mark, tail)? as usize != pages.len()
        || read_be32_at(mark, tail + 8)? as usize != rows.len()
    {
        return None;
    }
    Some(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> Vec<u8> {
        [
            0x914u16, 0, 1, 0, 5, 0, 2, 0, 4, 5, 3, 3, 0x82, 4, 0x1003, 1, 3, 0xfff2, 2,
        ]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect()
    }

    #[test]
    fn vertical_toc_titles_preserve_duplicate_paragraphs_and_reject_changed_caches() {
        let mut doc = Document::new(Metadata::default(), Vec::new());
        for label in ["6", "12"] {
            doc.push_toc_entry(DocumentTocEntry::new(
                "章",
                label,
                TextSourceSpan::new(0, 2, 0, 1),
            ));
        }
        let mut paragraphs = vec![(0, "目次".into()), (1, "章".into()), (2, "章12".into())];
        let front = GingaFrontMatterIndices {
            title_index: 0,
            toc_start_index: 0,
            body_title_index: 3,
            body_start_index: 4,
        };
        let lines = projected_ginga_toc_page(&doc, &paragraphs, front, 20).unwrap();
        let titles = lines
            .iter()
            .filter(|l| l.text().starts_with("章"))
            .collect::<Vec<_>>();
        assert_eq!(titles.len(), 2);
        for (i, title) in titles.iter().enumerate() {
            assert_eq!(title.paragraph_index(), Some(i + 1));
            assert_eq!(title.char_end(), 1);
            assert!(title.text().ends_with(doc.toc_entries()[i].page_label()));
        }
        paragraphs[2].1 = "章13".into();
        assert!(projected_ginga_toc_page(&doc, &paragraphs, front, 20).is_none());
    }

    #[test]
    fn vertical_columns_require_the_entire_body_before_the_reset() {
        let good = line();
        assert_eq!(columns(&good, 12).unwrap().len(), 3);
        assert!(columns(&good, 11).is_none());
        assert!(columns(&good, 13).is_none());
        for length in 0..good.len() {
            assert!(columns(&good[..length], 12).is_none());
        }
        for (at, word) in [
            (8, 4u16),
            (16, 3),
            (18, 0),
            (20, 0),
            (22, 0x8000),
            (24, 0x8002),
            (30, 2),
            (32, 2),
            (34, 1),
            (36, 0),
        ] {
            let mut bad = good.clone();
            bad[at..at + 2].copy_from_slice(&word.to_be_bytes());
            assert!(columns(&bad, 12).is_none(), "offset {at}");
        }
    }

    #[test]
    fn vertical_pages_require_independent_row_and_paper_boundaries() {
        let mut rows = columns(&line(), 12).unwrap();
        let mut mark = vec![0; 12 + 84 * 3];
        let mut paper = vec![0; 12 + 8 * 3];
        let put = |b: &mut [u8], at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_be_bytes());
        for (target, stride) in [(&mut mark, 16), (&mut paper, 12)] {
            put(target, 0, 3);
            put(target, 4, stride);
            put(target, 8, 2);
        }
        for (i, (a, b)) in [(0, 1), (2, 2), (3, 42)].into_iter().enumerate() {
            let m = 12 + i * 84;
            put(&mut mark, m, i as u32);
            put(&mut mark, m + 4, 0x10000);
            put(&mut mark, m + 8, a);
            put(&mut mark, m + 12, b);
            put(&mut paper, 12 + i * 8, i as u32);
            put(&mut paper, 16 + i * 8, 0x10010);
        }
        assert_eq!(partitions(&rows, &mark, &paper).unwrap(), [0..2, 2..3]);
        for (at, word) in [
            (4, 17),
            (16, 0x30000),
            (24, 2),
            (96, 0),
            (104, 1),
            (108, u32::MAX),
            (188, 4),
        ] {
            let mut bad = mark.clone();
            put(&mut bad, at, word);
            assert!(partitions(&rows, &bad, &paper).is_none(), "offset {at}");
        }
        assert!(partitions(&rows, &mark[..188], &paper).is_none());
        assert!(partitions(&rows, &mark, &paper[..27]).is_none());
        rows[2].flag_word &= !1;
        assert!(partitions(&rows, &mark, &paper).is_none());
    }
}
