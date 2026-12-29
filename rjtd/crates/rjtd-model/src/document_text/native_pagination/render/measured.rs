//! Reuse exact source boundaries in a compact generated document. The
//! boundaries come from the editor's measured layout. Offsets inside a
//! page are estimates from the stored sizes, pitch and paragraph spacing.
use super::*;

pub(super) fn plan(doc: &Document, flow: &DocumentTextFlow) -> Option<Vec<NativePageLinePlan>> {
    let rows = doc.checked_line_layout()?;
    let runs = source_runs(doc, true)?;
    let styles = doc.text_style_runs();
    // Each supported data band has a leading boundary. Boundaries
    // occupy source records, but are not additional rows of text.
    let mut bands = std::collections::BTreeMap::new();
    for grid in doc.editable_table_sources()? {
        for row in grid.rows {
            bands.insert(row.boundary, false);
            bands.insert(row.data, true);
        }
        bands.insert(grid.footer, false);
    }
    let font = u32::from(doc.default_font_size_mm100_candidate()?);
    let mut plan = Vec::with_capacity(rows.len());
    let mut page = 0;
    let mut top = 0u32;
    let mut format = JtdParagraphFormat::default();
    let mut run = 0;
    let mut chars = "".chars();
    let mut cursor = 0;
    let mut pos = 0;
    let mut events = flow.events().iter().peekable();
    for (record, line) in rows.iter().enumerate() {
        let start = line.unit_start;
        let end = rows
            .get(record + 1)
            .map_or(flow.source_span().unit_end(), |x| x.unit_start);
        if record != 0 && line.page_start {
            page += 1;
            top = 0;
        }
        let mut is_end = false;
        let mut reading = false;
        while let Some(event) = events.next_if(|e| e.unit_start() < end) {
            if event.unit_start() == start && event.record_class() == Some(16) {
                format = JtdParagraphFormat::from_record(event.raw_words()).unwrap_or_default();
            }
            reading |=
                event.kind() == DocumentTextFlowKind::SkippedInline && event.is_reading_frame();
        }
        let mut height = 0;
        let k = styles.partition_point(|s| s.units.end <= start);
        for s in styles[k..].iter().take_while(|s| s.units.start < end) {
            if let Some(DocumentSourceFontSize::Mm100(v)) = s.size {
                height = height.max(u32::from(v));
            }
        }
        if height == 0 {
            height = font;
        }
        let mut pitch = match format.line {
            JtdLineSpacing::Inherit => height * 17 / 10,
            JtdLineSpacing::FixedMm100(v) => u32::from(v).max(height),
            JtdLineSpacing::Permille(v) => height * u32::from(v).max(1000) / 1000,
        };
        if reading {
            pitch += height / 2;
        }
        let band = bands.get(&start);
        match band {
            Some(false) => pitch = 0,
            // Allow the same nominal six CSS pixels above and below the
            // text as in the editor. No printer height is inferred.
            Some(true) => pitch = pitch.max(font * 17 / 10) + 318,
            None => {}
        }
        let raise = if reading && band.is_none() {
            height / 2
        } else {
            0
        };
        let mut append = |paragraph, first, last, top: u32| {
            plan.push(NativePageLinePlan {
                page,
                record,
                paragraph,
                start: first,
                end: last,
                grid_columns: None,
                indexed_top_mm100: Some(top.saturating_add(raise)),
                compact_format: Some((format, height as u16)),
            });
        };
        let mut group = None;
        // Walk each UTF-16 span once, including astral characters and
        // reading bases. Blank lines and control-only lines retain a slot.
        while let Some(&(paragraph, offset, ref span, value)) = runs.get(run) {
            if span.unit_start() >= end || cursor >= end {
                break;
            }
            if cursor < span.unit_start() || cursor == 0 {
                chars = value.chars();
                cursor = span.unit_start();
                pos = offset;
            }
            if cursor < start {
                return None;
            }
            let first = pos;
            let stop = span.unit_end().min(end);
            while cursor < stop {
                let c = chars.next()?;
                cursor += c.len_utf16();
                pos += 1;
            }
            if cursor != stop {
                return None;
            }
            if span.unit_end() == stop {
                run += 1;
                cursor = 0;
            }
            if first == pos {
                continue;
            }
            if let Some((old, a, b)) = group {
                if old == paragraph && b == first {
                    group = Some((old, a, pos));
                    continue;
                }
                append(Some(old), a, b, top);
                if band.is_none() {
                    top = top.checked_add(pitch)?;
                }
            }
            group = Some((paragraph, first, pos));
        }
        if let Some((p, a, b)) = group {
            append(Some(p), a, b, top);
        } else {
            append(None, 0, 0, top);
        }
        top = top.checked_add(pitch)?;
        if let Some(data) = document_text_raw_stream(doc)
            && end > start
        {
            is_end = matches!(data.get(end * 2 - 2..end * 2), Some([0, 10 | 12 | 14]));
        }
        if is_end {
            top = top.checked_add(match format.after {
                JtdAfterSpace::Inherit => 0,
                JtdAfterSpace::Mm100(v) => u32::from(v),
                JtdAfterSpace::Permille(v) => height * u32::from(v) / 1000,
            })?;
            format = JtdParagraphFormat::default();
        }
    }
    (run == runs.len()).then_some(plan)
}
