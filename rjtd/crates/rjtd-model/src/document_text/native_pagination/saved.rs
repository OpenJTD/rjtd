//! Source evidence shared by inspection and horizontal pagination. A named
//! body has one physical span. Ordered QLST parts have independent style tails
//! and padding, but the same logical row and visible-text coordinates.
use super::source::*;
use crate::*;
use rjtd_core::document_text::DocumentTextSourceSpan;
use rjtd_core::layout_mark::line_mark::{
    BASE_UNIT, LineMarkDeltas, LineMarkInterval, terminal_reset,
};

pub(super) struct SavedRow {
    pub source: NativeSourceLineRange,
    #[cfg(feature = "rendering")]
    pub flags: u16,
}

#[derive(Debug)]
pub(super) struct Rejection {
    reason: &'static str,
    record: Option<usize>,
}

impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason)?;
        if let Some(record) = self.record {
            write!(f, "\trecord={record}")?;
        }
        Ok(())
    }
}

impl Rejection {
    pub fn at(mut self, record: usize) -> Self {
        self.record = Some(record);
        self
    }
}

pub(super) fn reject(reason: &'static str) -> Rejection {
    Rejection {
        reason,
        record: None,
    }
}

type Checked<T> = std::result::Result<T, Rejection>;

// Leave named tables, sections, fields and explicit paragraph records to
// their own profiles. Once selected, a failed check must not retry through
// the less restrictive positive-delta walk.
pub(super) fn is_body(doc: &Document, flow: &DocumentTextFlow) -> bool {
    if flow.source_span().unit_start() != BASE_UNIT {
        return true;
    }
    raw_stream_bytes(doc, "/LineMark").is_some_and(|line| line.starts_with(&[9, 0x15]))
        && flow
            .events()
            .iter()
            .find(|e| e.kind() != DocumentTextFlowKind::Text)
            .is_none_or(|e| e.kind() == DocumentTextFlowKind::Record && e.is_reading_frame())
}

pub(super) fn rows(doc: &Document, flow: &DocumentTextFlow) -> Checked<Vec<SavedRow>> {
    let bytes = document_text_raw_stream(doc).ok_or(reject("missing-body"))?;
    let named = flow.source_span().unit_start() == BASE_UNIT;
    let spans = if named {
        let span = map_document_text(bytes)
            .content_span()
            .ok_or(reject("body-span"))?;
        if span.unit_start() != BASE_UNIT || span.unit_end() != flow.source_span().unit_end() {
            return Err(reject("body-span"));
        }
        vec![span]
    } else {
        ordered_qlst_spans(bytes).ok_or(reject("unordered-or-invalid-parts"))?
    };
    let groups = payload_groups(flow, &spans)?;
    let runs = source_runs(doc, !groups.is_empty()).ok_or(reject("source-binding"))?;
    let visible = checked_visible_units(flow, &runs).ok_or(reject("visible-text"))?;
    let line = raw_stream_bytes(doc, "/LineMark").ok_or(reject("missing-line-mark"))?;
    let mut intervals = saved_rows(line, &spans, visible, named)?;
    physical_rows(&mut intervals, &spans).ok_or(reject("physical-boundary"))?;
    verify_row_boundaries(doc, flow, &intervals, &groups)?;

    let mut offsets = sequential_offsets();
    let mut paragraph_count = 0;
    let mut rows = Vec::with_capacity(intervals.len());
    for row in intervals {
        let (paragraph, chars) =
            source_char_range_by(row.unit_start..row.unit_end, &runs, &mut offsets)
                .ok_or(reject("character-boundary").at(row.record_index))?;
        let starts = row.flag_word & 2 != 0;
        // A blank slot contains one LF or, at the end of the body, only
        // the implicit terminator. The paragraph flags already match the LFs.
        let blank = starts && row.delta() <= 1;
        let paragraph = paragraph.or_else(|| {
            (blank
                && matches!(doc.blocks().get(paragraph_count), Some(Block::Paragraph(p)) if p.inlines().is_empty()))
                .then_some(paragraph_count)
        });
        paragraph_count += usize::from(starts && paragraph.is_some());
        if starts != (chars.start == 0)
            || (paragraph.is_none() && !blank)
            || paragraph.is_some_and(|index| index + 1 != paragraph_count)
        {
            return Err(reject("paragraph-binding").at(row.record_index));
        }
        rows.push(SavedRow {
            source: NativeSourceLineRange {
                record: row.record_index,
                paragraph,
                start: chars.start,
                end: chars.end,
                source_units: (row.unit_start, row.unit_end),
            },
            #[cfg(feature = "rendering")]
            flags: row.flag_word,
        });
    }
    if paragraph_count != doc.blocks().len() {
        return Err(reject("paragraph-count"));
    }
    Ok(rows)
}

fn saved_rows(
    line: &[u8],
    spans: &[DocumentTextSourceSpan],
    visible_units: usize,
    named: bool,
) -> Checked<Vec<LineMarkInterval>> {
    let deltas = LineMarkDeltas::new(line);
    let count = deltas
        .complete_count()
        .and_then(|n| n.checked_sub(1))
        .ok_or(reject("line-counts"))?;
    if !line.starts_with(&[9, 0x15, 0, 0, 0, 1])
        || count == 0
        || read_be32_at(line, 6) != Some(count as u32 + 1)
        || read_be32_at(line, 10) != Some(count as u32 + 1)
        || read_be32_at(line, 14) != Some(count as u32)
    {
        return Err(reject("line-counts"));
    }
    let (last, flags) = deltas.record(count).ok_or(reject("terminal-record"))?;
    let reset = terminal_reset(visible_units);
    // Some short named originals have an unrelated negative stop value.
    // Preserve that unambiguous stop, never infer a positive or zero reset
    // from its sign. Indexed bodies always require an exact visible reset.
    let short_stop = named && last < 0 && visible_units <= usize::from(i16::MIN.unsigned_abs()) - 2;
    if flags != 2 || (last != reset && !short_stop) {
        return Err(reject("terminal-reset").at(count));
    }
    let mut rows: Vec<_> = deltas.intervals().take(count).collect();
    let end = spans
        .iter()
        .try_fold(BASE_UNIT, |n, s| {
            n.checked_add(s.unit_end() - s.unit_start())
        })
        .ok_or(reject("line-coverage"))?;
    if rows.len() != count
        || rows[0].flag_word & 3 != 3
        || rows[count - 1].unit_end.checked_sub(1) != Some(end)
    {
        return Err(reject("line-coverage"));
    }
    // The implicit terminator after the last row has no physical payload.
    rows[count - 1].unit_end = end;
    Ok(rows)
}

fn payload_groups<'a>(
    flow: &'a DocumentTextFlow,
    spans: &[DocumentTextSourceSpan],
) -> Checked<Vec<FramedRuby<'a>>> {
    let events = flow.events();
    let mut groups = Vec::new();
    for span in spans {
        let start = events.partition_point(|e| e.unit_end() <= span.unit_start());
        let end = events.partition_point(|e| e.unit_start() < span.unit_end());
        let mut body = events.get(start..end).ok_or(reject("part-boundary"))?;
        if body.first().map(|e| e.unit_start()) != Some(span.unit_start())
            || !body.last().is_some_and(|e| {
                e.unit_end() == span.unit_end()
                    || (e.kind() == DocumentTextFlowKind::Opaque && e.unit_end() > span.unit_end())
            })
        {
            return Err(reject("part-boundary"));
        }
        while let Some(event) = body.first() {
            if event.kind() == DocumentTextFlowKind::Text {
                // Text decoding and source binding establish the boundaries.
                // Glyph width and font choice do not decide whether text exists.
                if event.text().chars().any(|c| c != '\n' && c.is_control()) {
                    return Err(reject("text-control"));
                }
                body = &body[1..];
            } else {
                let group = body
                    .get(..9)
                    .and_then(|g| framed_ruby_events(g, span.unit_end()))
                    .ok_or(reject("unsupported-frame"))?;
                groups.push(group);
                body = &body[9..];
            }
        }
    }
    Ok(groups)
}

fn verify_row_boundaries(
    doc: &Document,
    flow: &DocumentTextFlow,
    rows: &[LineMarkInterval],
    mut groups: &[FramedRuby<'_>],
) -> Checked<()> {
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
        return Err(reject("paragraph-breaks"));
    }
    let mut ruby = doc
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
    for row in rows {
        let count = groups.partition_point(|g| g.start < row.unit_end);
        if row.flag_word & !0x1003 != 0 || (row.flag_word & 0x1000 != 0) != (count != 0) {
            return Err(reject("line-flags").at(row.record_index));
        }
        for group in &groups[..count] {
            let base = group.base;
            let reading = group.reading;
            let invalid = || reject("ruby-binding").at(row.record_index);
            let r = ruby.next().ok_or_else(invalid)?;
            if row.unit_start > group.start
                || row.unit_end < group.end
                || r.base_text() != base.text()
                || r.annotation_text() != reading.text()
                || Some(r.annotation_selector()) != reading.selector()
                || r.base_source_span().map(TextSourceSpan::unit_start)
                    != Some(base.unit_start() + 1)
            {
                return Err(invalid());
            }
        }
        groups = &groups[count..];
    }
    if !groups.is_empty() || ruby.next().is_some() {
        return Err(reject("ruby-count"));
    }
    Ok(())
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
