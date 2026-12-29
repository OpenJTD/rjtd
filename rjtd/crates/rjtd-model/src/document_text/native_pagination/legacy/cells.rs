//! Read-only cell geometry. A physical row can be a divider, part of a
//! multiline cell, or contain unused padding outside the last vertical rule.
use super::*;
use borders::{RecordedRuleProfile, Rules, SheetRules};

/// One cell inferred from a closed, recorded grid. All indices are zero-based.
/// This projection grants no write access to the underlying table.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedTableCell {
    pub table_index: usize,
    pub row_index: usize,
    pub column_index: usize,
    /// Left, top, width, height in CSS pixels on the requested sheet.
    pub bounds: [f32; 4],
    pub text: String,
    /// DocumentText UTF-16 offsets of the physical cell headers in source order.
    pub header_units: Vec<usize>,
}

impl DocumentCore {
    /// Return complete rectangular grids only. Missing or contradictory
    /// boundaries leave the existing text and border projections untouched.
    pub fn recorded_table_cells(&self, page_index: usize) -> Option<Vec<RecordedTableCell>> {
        if self.recorded_layout.is_some() {
            return self.projected_table_cells(page_index, None);
        }
        if page_index != 0 || self.page_count() != 1 {
            return None;
        }
        let layout = self.page_layout_for(0);
        let form = observed_form_text_projection(&self.document, layout, 1);
        let recorded = shanai_lan_document_text_projection(&self.document, layout, 1);
        let projection = PageTableProjection::new(
            self,
            1,
            layout,
            self.writing_mode,
            self.page_lines(0).ok()?,
            form.as_ref(),
            recorded.as_ref(),
        );
        self.projected_table_cells(0, Some(&projection))
    }

    pub(crate) fn projected_table_cells(
        &self,
        page_index: usize,
        projection: Option<&PageTableProjection<'_>>,
    ) -> Option<Vec<RecordedTableCell>> {
        if self.recorded_layout.is_none() {
            let projection = projection?;
            // A frame in the source alone does not establish that the
            // fallback renderer placed the text at the corresponding cells.
            if page_index != 0
                || self.page_count() != 1
                || (projection.tables.is_empty() && projection.rule_flow.is_none())
            {
                return None;
            }
            let flow = self.document.document_text_flow()?;
            let mut bands = Vec::new();
            for row in
                native_rule_bands(&self.document, self.page_layout_for(0), self.writing_mode)?
            {
                let (mut grid, side, divider) = band(row.range.clone(), flow, row.offset)?;
                if row.xs.len() != grid.edges.len() {
                    return None;
                }
                grid.xs = row.xs;
                bands.push(Band {
                    range: row.range,
                    grid,
                    side,
                    divider,
                    y: row.y,
                });
            }
            return collect_cells(flow, bands);
        }
        match self.recorded_layout.as_ref()?.rules.as_ref()? {
            Rules::Sheets(sheet) if sheet.profile == RecordedRuleProfile::Tracked => sheet.cells(
                self.document.document_text_flow()?,
                page_index.checked_add(1)?,
            ),
            Rules::Section { page, cells, .. } if *page == page_index => Some(cells.clone()),
            _ => None,
        }
    }
}

impl RecordedTableCell {
    pub(crate) fn push_layer(&self, out: &mut String) {
        use std::fmt::Write;
        let [x, y, w, h] = self.bounds;
        write!(out,r#"{{"type":"tableCell","projectionKind":"recordedTableCell","source":"DocumentText","sourceBacked":true,"decoded":false,"geometryDecoded":false,"tableIndex":{},"rowIndex":{},"columnIndex":{},"headerUnits":{:?},"text":{},"bbox":{{"x":{x:.3},"y":{y:.3},"width":{w:.3},"height":{h:.3}}}}}"#, self.table_index,self.row_index,self.column_index,self.header_units,json_string(&self.text)).unwrap();
    }
}

#[derive(PartialEq)]
struct Grid {
    extent: u16,
    edges: Vec<u16>,
    xs: Vec<f32>,
}

struct Band {
    range: std::ops::Range<usize>,
    grid: Grid,
    side: u16,
    divider: bool,
    y: f32,
}

// The same walk as the stroke renderer proves that all openings match
// the independent 0030 records. Here require continuous full-width rules
// and the same vertical direction at each junction as well.
fn band(
    range: std::ops::Range<usize>,
    flow: &DocumentTextFlow,
    prefix: usize,
) -> Option<(Grid, u16, bool)> {
    let header = flow.record_at(range.start)?;
    let [extent, 0, inset, pairs @ ..] = header.table_row_header_fields(prefix)? else {
        return None;
    };
    let cells = flow
        .events_overlapping(range)
        .filter(|e| e.record_class() == Some(0x30))
        .map(|e| (e.raw_words()[4], e.raw_words()[5]));
    let mut edges = Vec::new();
    let mut direction = None;
    let mut horizontal = None;
    borders::walk(
        *extent,
        *inset,
        pairs,
        cells,
        RecordedRuleProfile::Tracked,
        |_, state, at, end| {
            if state & 3 != 0 {
                let side = state & 3;
                if direction.replace(side).is_some_and(|prev| prev != side) {
                    return None;
                }
                edges.push(u16::try_from(at).ok()?);
            }
            if state & 4 != 0 {
                let (left, right) = horizontal.get_or_insert((at, at));
                if *right != at || *left >= end {
                    return None;
                }
                *right = end;
            }
            Some(())
        },
    )?;
    if edges.len() < 2 {
        return None;
    }
    if let Some((a, b)) = horizontal
        && (a != u32::from(edges[0]) || b != u32::from(*edges.last()?))
    {
        return None;
    }
    Some((
        Grid {
            extent: *extent,
            edges,
            xs: Vec::new(),
        },
        direction?,
        horizontal.is_some(),
    ))
}

impl SheetRules {
    fn cells(&self, flow: &DocumentTextFlow, page: usize) -> Option<Vec<RecordedTableCell>> {
        let mut bands = Vec::new();
        let mut previous = None;
        for row in self.rows.iter().filter(|r| r.page == page) {
            let range = row.start..row.end;
            let prefix = if flow.record_at(row.start)?.raw_words().get(4..7) == Some(&[0x24, 1, 1])
            {
                3
            } else {
                0
            };
            let (mut grid, side, divider) = band(range.clone(), flow, prefix)?;
            if side != 2 && previous != Some(row.top) {
                return None;
            }
            for &edge in &grid.edges {
                grid.xs
                    .push(hundredth_millimeters_to_css_px(row.left.checked_add(
                        (u64::from(row.width) * u64::from(edge) / u64::from(grid.extent)) as u32,
                    )?));
            }
            let pitch = u32::from(row.height) + self.gap;
            let y = hundredth_millimeters_to_css_px(
                row.top.checked_sub(self.gap / 2)?.checked_add(pitch / 2)?,
            );
            previous = Some(row.top.checked_add(pitch)?);
            bands.push(Band {
                range,
                grid,
                side,
                divider,
                y,
            });
        }
        collect_cells(flow, bands)
    }
}

fn collect_cells(flow: &DocumentTextFlow, bands: Vec<Band>) -> Option<Vec<RecordedTableCell>> {
    let mut cells = Vec::new();
    let mut open = None;
    let mut table = 0;
    let mut line = 0;
    let mut start = 0;

    let mut top = 0.;
    for Band {
        range,
        grid,
        side,
        divider,
        y,
    } in bands
    {
        let columns = grid.edges.len() - 1;
        if side == 2 && divider && open.is_none() {
            open = Some(grid);
            start = cells.len();
            line = 0;
        } else {
            if open.as_ref() != Some(&grid) {
                return None;
            }
            match (side, divider) {
                (3, false) => {
                    let mut col = 0;
                    let mut current = None;
                    for event in flow.events_overlapping(range) {
                        if event.record_class() == Some(0x30) {
                            let [a, b] = event.raw_words()[4..6] else {
                                return None;
                            };
                            current = None;
                            if b < grid.edges[0] || a > *grid.edges.last()? {
                                continue;
                            }
                            if col >= columns
                                || a != grid.edges[col].checked_add(1)?
                                || b.checked_add(1)? != grid.edges[col + 1]
                            {
                                return None;
                            }
                            if cells.len() == start + col {
                                let x = grid.xs[col];
                                let width = grid.xs[col + 1] - x;
                                if width <= 0. {
                                    return None;
                                }
                                cells.push(RecordedTableCell {
                                    table_index: table,
                                    row_index: line,
                                    column_index: col,
                                    bounds: [x, top, width, 0.],
                                    text: String::new(),
                                    header_units: Vec::new(),
                                });
                            }
                            let cell = &mut cells[start + col];
                            if !cell.header_units.is_empty() {
                                cell.text.push('\n')
                            }
                            cell.header_units.push(event.unit_start());
                            current = Some(start + col);
                            col += 1;
                        } else if event.kind() == DocumentTextFlowKind::Text {
                            cells[current?].text.push_str(event.text());
                        }
                    }
                    if col != columns {
                        return None;
                    }
                }
                (1 | 3, true) => {
                    if cells.len() - start != columns {
                        return None;
                    }
                    for cell in &mut cells[start..] {
                        cell.bounds[3] = y - cell.bounds[1];
                        if cell.bounds[3] <= 0. {
                            return None;
                        }
                    }
                    start = cells.len();
                    line += 1;
                    if side == 1 {
                        open = None;
                        table += 1;
                    }
                }
                _ => return None,
            }
        }
        if divider {
            top = y;
        }
    }
    (open.is_none() && table > 0).then_some(cells)
}

#[cfg(test)]
mod tests {
    use super::*;
    use borders::RuleRow;
    use rjtd_core::document_text::map_document_text;

    fn grids() -> (SheetRules, DocumentTextFlow) {
        let mut rows = Vec::new();
        let mut body = Vec::<u16>::new();
        let mut row = |state: u16, text: Option<u16>| {
            let start = 16 + body.len();
            let content = state == 19;
            body.extend([
                28,
                16,
                23,
                0,
                143,
                11,
                12,
                0,
                0,
                state,
                0,
                if content { 0 } else { 20 },
                6,
                state & !4,
                0,
                0,
                1,
                65535,
                0,
                23,
                0,
                16,
                31,
            ]);
            if content {
                body.extend([28, 48, 12, 0, 2, 8, 255, 0, 12, 0, 48, 31]);
                body.extend(text);
            }
            body.extend([28, 48, 12, 0, 10, 12, 255, 0, 12, 0, 48, 31, 14]);
            rows.push(RuleRow {
                page: 1,
                height: 300,
                start,
                end: 16 + body.len(),
                left: 500,
                width: 1200,
                top: 500 + rows.len() as u32 * 400,
            });
        };
        for (state, text) in [
            (22, None),
            (19, Some(65)),
            (19, Some(66)),
            (23, None),
            (19, None),
            (21, None),
            (22, None),
            (19, Some(67)),
            (21, None),
        ] {
            row(state, text);
        }
        let mut bytes = vec![0; 32];
        bytes[..8].copy_from_slice(b"SsmgV.01");
        bytes[20..28].copy_from_slice(b"TextV.01");
        bytes[28..32].copy_from_slice(&(body.len() as u32).to_be_bytes());
        bytes.extend(body.into_iter().flat_map(u16::to_be_bytes));
        let flow = DocumentTextFlow::from_map("/DocumentText", &bytes, &map_document_text(&bytes));
        (
            SheetRules {
                rows,
                profile: RecordedRuleProfile::Tracked,
                gap: 100,
            },
            flow,
        )
    }

    #[test]
    fn closed_grids_keep_empty_cells_and_collect_physical_continuations() {
        let (sheet, flow) = grids();
        let cells = sheet.cells(&flow, 1).unwrap();
        assert_eq!(cells.len(), 3);
        assert_eq!(cells[0].text, "A\nB");
        assert_eq!(cells[0].header_units.len(), 2);
        assert_eq!(cells[1].text, "");
        assert_eq!((cells[1].table_index, cells[1].row_index), (0, 1));
        assert_eq!((cells[2].table_index, cells[2].row_index), (1, 0));
        assert_eq!(cells[2].text, "C");
        assert!(cells[0].bounds[3] > cells[1].bounds[3]);
        assert!(sheet.cells(&flow, 2).is_none());
    }

    #[test]
    fn incomplete_or_displaced_rules_never_expose_partial_grids() {
        let (mut sheet, flow) = grids();
        sheet.rows[2].left += 1;
        assert!(sheet.cells(&flow, 1).is_none());
        sheet.rows[2].left -= 1;
        sheet.rows.pop();
        assert!(sheet.cells(&flow, 1).is_none());
    }
}
