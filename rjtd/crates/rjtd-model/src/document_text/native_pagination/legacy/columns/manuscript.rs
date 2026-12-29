//! Place source-validated vertical manuscript columns on paired sheets.
use super::super::super::manuscript::{Grid, PARAGRAPH, STYLED_PARAGRAPH};
use super::*;

impl Document {
    pub(crate) fn manuscript_layout_hint(&self) -> Option<SourceDocumentLayoutHint> {
        let grid = Grid::read(self)?;
        let mut layout = page_layout_from_size_mm100(grid.size);
        layout.source_margins = Some(
            grid.edges
                .map(|n| hundredth_millimeters_to_css_px(u32::from(n))),
        );
        Some(SourceDocumentLayoutHint {
            basis: "vertical-manuscript-grid-candidate",
            fallback_layout: layout,
            writing_mode: WritingMode::VerticalRl,
            override_decoded_layout: true,
            margin_override_px: None,
            vertical_wrap_columns_override: Some(grid.half_cells),
        })
    }
}

impl DocumentCore {
    pub(crate) fn manuscript_panel_count(&self) -> Option<usize> {
        // The last saved column is only present after the full source,
        // panel boundaries and the recovered tail have passed project().
        let last = self.pages.last()?.last()?.recorded_column?.record?;
        let columns = Grid::read(&self.document)?.columns;
        Some(last / columns + 1)
    }
}

pub(super) fn project(doc: &Document, line: &[u8]) -> Option<ColumnPages> {
    let grid = Grid::read(doc)?;
    let flow = doc.document_text_flow()?;
    let data = raw_stream_bytes(doc, "/DocumentText")?;
    let end = flow.source_span().unit_end();
    let rows = grid.rows(doc, line, data)?;
    if flow.source_span().unit_start() != BASE_UNIT
        || (read_be32_at(data, 28)? as usize).checked_add(BASE_UNIT)? != end
    {
        return None;
    }
    let [_, right, top, _] = grid.edges.map(u32::from);
    let right = grid.size.0 - right - (grid.pitch - u32::from(grid.font)) / 2;
    let panel_step = grid.panel_width()? + grid.gutter;
    let runs = source_runs(doc, false)?;
    if runs.is_empty() || !current_text(doc, &runs) {
        return None;
    }
    let paragraphs = document_paragraph_texts(doc);
    let mut pages = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let mut header = false;
        for event in flow.events_overlapping(row.unit_start..row.unit_end) {
            if event.kind() == DocumentTextFlowKind::Text {
                continue;
            }
            if event.unit_start() != row.unit_start
                || event.unit_end() > row.unit_end
                || (event.raw_words() != PARAGRAPH && event.raw_words() != STYLED_PARAGRAPH)
            {
                return None;
            }
            header = true;
        }
        if row.flag_word > 3 || (row.flag_word & 2 != 0) != header {
            return None;
        }
        let range = native_page_source_line_range(row, &runs)?;
        let units = match range.paragraph {
            Some(p) => text_display_column_width(&text_by_char_range(
                &paragraphs.get(p)?.1,
                range.start,
                range.end,
            )),
            None if i + 1 == rows.len() && row.delta() == 11 => 0,
            None => return None,
        };
        let cell = grid.cell_height(units)?;
        let panel = i / grid.columns % 2;
        if i.is_multiple_of(2 * grid.columns) {
            pages.push(Vec::new());
        }
        let position = RecordedColumn {
            record: Some(i),
            right: right
                .checked_sub(panel as u32 * panel_step + (i % grid.columns) as u32 * grid.pitch)?,
            top: top + u32::from(cell.checked_sub(grid.font)?) / 2,
            font: grid.font,
            cell: Some(cell),
        };
        pages.last_mut()?.push(Column {
            paragraph: range.paragraph,
            chars: range.start..range.end,
            toc: None,
            position: Some(position),
        });
    }
    Some(ColumnPages {
        pages,
        grid: grid.half_cells,
    })
}
