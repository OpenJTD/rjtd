//! Bind ordered, unstyled QLST fragments in logical UTF-16 coordinates.
//! Only physical row endpoints escape this module. Never attach a synthetic
//! contiguous source span to a model inline or include padding in its text.
use super::*;
use rjtd_core::document_text::{DocumentTextStyleResolver, map_document_text_content};

pub(super) fn rows(doc: &Document) -> Option<Vec<SavedRow>> {
    let bytes = document_text_raw_stream(doc)?;
    let spans = ordered_qlst_spans(bytes)?;
    if spans.len() < 2 {
        return None;
    }
    let styles = DocumentTextStyleResolver::from_qlst_bytes(bytes)?;
    if styles
        .source_ranges()
        .any(|r| styles.style_at_unit(r.start) != Some(Default::default()))
    {
        return None;
    }
    let mut content = Vec::new();
    let mut seams = Vec::new();
    for span in &spans {
        content.extend_from_slice(bytes.get(span.byte_start()..span.byte_end())?);
        seams.push(content.len() / 2);
    }
    let map = map_document_text_content(&content);
    let flow = DocumentTextFlow::from_map("/DocumentText", &content, &map);
    let mut events = flow.events();
    let mut groups = Vec::new();
    let mut split = false;
    while let Some(event) = events.first() {
        if event.kind() == DocumentTextFlowKind::Text {
            if event.text().chars().any(|c| c != '\n' && c.is_control()) {
                return None;
            }
            events = &events[1..];
        } else {
            let group = framed_ruby_events(events.get(..9)?, content.len() / 2)?;
            let i = seams.partition_point(|&end| end <= group.start);
            // Keep the closing footer in one part, as in the physical path.
            let footer = group.end.checked_sub(4)?;
            if seams[seams.partition_point(|&end| end <= footer)] < group.end {
                return None;
            }
            split |= seams[i] < group.end;
            groups.push(group);
            events = &events[9..];
        }
    }
    if !split
        && !seams
            .iter()
            .any(|&end| matches!(read_be16_at(&content, end * 2), Some(0xdc00..=0xdfff)))
    {
        return None;
    }
    let runs = logical_runs(doc, &groups, &content)?;
    let visible = checked_visible_units(&flow, &runs)?;
    let line = raw_stream_bytes(doc, "/LineMark")?;
    let mut intervals = saved_rows(doc, line, &spans, visible, false).ok()?;
    let mut physical = intervals.clone();
    physical_rows(&mut physical, &spans)?;
    for row in &mut intervals {
        row.unit_start -= BASE_UNIT;
        row.unit_end -= BASE_UNIT;
    }
    // logical_runs checked the exact model position for
    // each group, including bases without a contiguous physical source.
    verify_row_boundaries(doc, &flow, &intervals, &groups, |g, r| g.matches_text(r)).ok()?;
    let mut rows = bind_rows(doc, &runs, &intervals).ok()?;
    for (row, original) in rows.iter_mut().zip(physical) {
        row.source.source_units = (original.unit_start, original.unit_end);
    }
    Some(rows)
}

fn logical_runs<'a>(
    doc: &'a Document,
    groups: &[FramedRuby<'_>],
    content: &[u8],
) -> Option<Vec<NativeSourceTextRun<'a>>> {
    let mut groups = groups.iter();
    let mut runs = Vec::new();
    let mut cursor = 0;
    for (index, block) in doc.blocks().iter().enumerate() {
        let Block::Paragraph(p) = block else {
            return None;
        };
        if index > 0 {
            if read_be16_at(content, cursor * 2) != Some(10) {
                return None;
            }
            cursor += 1;
        }
        let mut offset = 0;
        for inline in p.inlines() {
            let (text, start) = match inline {
                Inline::Text(run) => {
                    let start = cursor;
                    for unit in run.text().encode_utf16() {
                        if read_be16_at(content, cursor * 2) != Some(unit) {
                            return None;
                        }
                        cursor += 1;
                    }
                    (run.text(), start)
                }
                Inline::Ruby(r) => {
                    let group = groups.next()?;
                    if cursor != group.start {
                        return None;
                    }
                    cursor = group.end;
                    (r.base_text(), group.base.unit_start() + 1)
                }
                _ => return None,
            };
            let end = start + text.encode_utf16().count();
            runs.push((
                index,
                offset,
                TextSourceSpan::new(start * 2, end * 2, start, end),
                text,
            ));
            offset += text.chars().count();
        }
    }
    (cursor * 2 == content.len() && groups.next().is_none()).then_some(runs)
}
