use super::*;
mod measured;
use crate::*;

/// SVG and the layer tree must agree on who paints a source span. Keep the
/// admitted native projections, border policy and fallback grids together.
#[derive(Default)]
pub(crate) struct PageTableProjection<'a> {
    pub(crate) unpainted_rows: bool,
    pub(crate) tables: Vec<NativeControlTableTextProjection>,
    pub(crate) control_flow: Option<NativeControlFlowTextProjection>,
    pub(crate) rule_flow: Option<NativeControlFlowTextProjection>,
    pub(crate) borders: Option<Vec<NativeRuleBorderSegment>>,
    pub(crate) grids: Vec<FirstPageTableGrid<'a>>,
}

impl<'a> PageTableProjection<'a> {
    pub(crate) fn new(
        core: &'a DocumentCore,
        page_number: usize,
        layout: PageLayout,
        writing_mode: WritingMode,
        lines: &[PageTextLine],
        form: Option<&ObservedFormTextProjection>,
        shanai_lan: Option<&ShanaiLanTextProjection>,
    ) -> Self {
        // Physical cells are already placed in the page flow.
        if lines
            .first()
            .is_some_and(|line| line.recorded_slot.is_some())
        {
            return Self {
                borders: core.recorded_rule_borders(page_number),
                ..Self::default()
            };
        }
        let document = &core.document;
        if !writing_mode.is_vertical()
            && form.is_none()
            && shanai_lan.is_none()
            && lines
                .first()
                .is_some_and(|line| line.indexed_top_mm100.is_some())
            && document.compact_page_setup().is_some()
            && let Some(projection) = measured::project(document, layout, lines)
        {
            return projection;
        }
        let mut tables =
            native_control_table_text_projections(document, layout, page_number, writing_mode);
        let control_flow = native_control_flow_text_projection(
            document,
            layout,
            page_number,
            writing_mode,
            &tables,
        );
        let (rule_flow, paint) = if shanai_lan.is_none() && form.is_none() {
            let paint = native_rule_paint(document, layout, Some(page_number), writing_mode);
            (
                rule_text_with_grid(
                    document,
                    layout,
                    page_number,
                    writing_mode,
                    &tables,
                    control_flow.as_ref(),
                    paint.as_ref(),
                ),
                paint,
            )
        } else {
            (None, None)
        };
        let grids = first_page_table_grids(
            core,
            page_number,
            layout,
            lines,
            form.is_some(),
            &tables,
            [rule_flow.as_ref(), control_flow.as_ref()],
        );
        if paint.is_some() {
            for table in &mut tables {
                table.border = None;
            }
        }
        Self {
            unpainted_rows: matches!(paint, Some(NativeRulePaint::Unverified))
                && lines
                    .iter()
                    .any(|line| line.native_line_mark_index.is_some()),
            tables,
            control_flow,
            rule_flow,
            borders: paint.and_then(NativeRulePaint::into_segments),
            grids,
        }
    }

    pub(crate) fn fragment_owner(
        &self,
        fragment: &PageLayerTextFragment,
    ) -> Option<TableFragmentOwner> {
        let span = fragment.source_span.as_ref()?;
        if native_control_table_text_projection_contains(&self.tables, span)
            || native_control_flow_text_projection_contains(self.control_flow.as_ref(), span)
            || native_control_flow_text_projection_contains(self.rule_flow.as_ref(), span)
        {
            return Some(TableFragmentOwner::Native);
        }
        self.grids.iter().enumerate().find_map(|(grid, item)| {
            let columns = item.render_layout.as_ref()?.column_count;
            let (row, column) = rendered_cell_for_span(item.candidate, columns, span)?;
            Some(TableFragmentOwner::GridCell { grid, row, column })
        })
    }

    pub(crate) fn has_rule_layout(&self) -> bool {
        self.unpainted_rows
            || self.rule_flow.is_some()
            || self.borders.is_some()
            || !self.tables.is_empty()
    }
}

pub(crate) enum TableFragmentOwner {
    Native,
    GridCell {
        grid: usize,
        row: usize,
        column: usize,
    },
}

/// Rows are in source order. A fragment in a gap or outside the rendered
/// columns must keep its ordinary text run, even inside the table's bounds.
pub(crate) fn rendered_cell_for_span(
    candidate: &TableCandidate,
    columns: usize,
    span: &TextSourceSpan,
) -> Option<(usize, usize)> {
    let (start, end) = match candidate.basis() {
        TextCountRangeOverlapBasis::Unit => (span.unit_start(), span.unit_end()),
        TextCountRangeOverlapBasis::Byte => (span.byte_start(), span.byte_end()),
    };
    if start >= end || start < candidate.source_start() || end > candidate.source_end() {
        return None;
    }
    let rows = candidate.intervals();
    let row = rows.partition_point(|interval| interval.source_end() <= start);
    let column = rows
        .get(row)?
        .column_segments()
        .iter()
        .take(columns)
        .position(|cell| {
            cell.source_start().is_some_and(|left| left <= start)
                && cell.source_end().is_some_and(|right| end <= right)
        })?;
    Some((row, column))
}

pub(crate) struct FirstPageTableGrid<'a> {
    pub(crate) candidate: &'a TableCandidate,
    pub(crate) grid: TableCandidateColumnGridCandidate,
    pub(crate) cell_source_ids: BTreeMap<(usize, usize), Vec<usize>>,
    pub(crate) suppression: Option<TableGridSuppression>,
    pub(crate) source_layout: Option<TableGridSourceDerivedLayout>,
    pub(crate) reference_layout_present: bool,
    pub(crate) reference_admission: TableGridReferenceFallbackAdmission,
    pub(crate) render_layout: Option<TableGridRenderLayout>,
}

#[derive(Clone, Copy)]
pub(crate) enum TableGridSuppression {
    SourceFlow,
    LaterPage,
}

impl TableGridSuppression {
    fn reason(self) -> &'static str {
        match self {
            Self::SourceFlow => "source-flow-text-placement-suppresses-table-fallback",
            Self::LaterPage => "table-text-flows-onto-later-page",
        }
    }
}

// A grid is painted as a whole on page one. If any of its source text flows
// onto a later page, keep the ordinary text on every page, including page one.
pub(crate) fn first_page_table_grids<'a>(
    core: &'a DocumentCore,
    page_number: usize,
    layout: PageLayout,
    lines: &[PageTextLine],
    form_present: bool,
    tables: &[NativeControlTableTextProjection],
    flows: [Option<&NativeControlFlowTextProjection>; 2],
) -> Vec<FirstPageTableGrid<'a>> {
    if page_number != 1 {
        return Vec::new();
    }
    let document = &core.document;
    let mut later_pages = None;
    document
        .table_candidates()
        .iter()
        .filter_map(|candidate| Some((candidate, candidate.column_segment_grid_candidate()?)))
        .enumerate()
        .map(|(index, (candidate, grid))| {
            let suppression =
                if native_control_text_projections_overlap_candidate(tables, flows, candidate) {
                    Some(TableGridSuppression::SourceFlow)
                } else if core.pages.len() > 1
                    && overlaps_later_page_text(
                        candidate,
                        later_pages.get_or_insert_with(|| later_page_text_ranges(core)),
                    )
                {
                    Some(TableGridSuppression::LaterPage)
                } else {
                    None
                };
            let reference_admission = match suppression {
                Some(reason) => TableGridReferenceFallbackAdmission {
                    allowed: false,
                    blocked_reason: Some(reason.reason()),
                },
                None => table_grid_reference_layout_visible_fallback_admission(document, candidate),
            };
            let source_layout = table_grid_source_derived_layout_candidate(
                layout,
                document,
                lines,
                index,
                candidate,
                grid.column_count(),
            );
            let reference = reference_table_grid_overlay_layout(
                layout,
                document,
                candidate,
                grid.column_count(),
            );
            // The same decision owns SVG painting, fallback text suppression and
            // the projection state reported by the page layer tree.
            let render_layout = source_layout
                .as_ref()
                .filter(|source| {
                    suppression.is_none()
                        && !form_present
                        && table_grid_source_derived_layout_is_renderable(source)
                })
                .map(TableGridRenderLayout::from_source_derived)
                .or_else(|| {
                    reference
                        .as_ref()
                        .filter(|_| reference_admission.allowed)
                        .map(TableGridRenderLayout::from_reference)
                });
            FirstPageTableGrid {
                candidate,
                cell_source_ids: BTreeMap::new(),
                grid,
                suppression,
                source_layout,
                reference_layout_present: reference.is_some(),
                reference_admission,
                render_layout,
            }
        })
        .collect()
}

fn overlaps_later_page_text(candidate: &TableCandidate, ranges: &[std::ops::Range<usize>]) -> bool {
    let Some(range) = candidate
        .basis()
        .unit_range(candidate.source_start(), candidate.source_end())
    else {
        return false;
    };
    let next = ranges.partition_point(|other| other.end <= range.start);
    ranges
        .get(next)
        .is_some_and(|other| other.start < range.end)
}

/// Source order can differ from page order. Combine only touching or overlapping
/// ranges so disjoint later-page fragments cannot suppress a grid in a gap.
fn later_page_text_ranges(core: &DocumentCore) -> Vec<std::ops::Range<usize>> {
    let mut ranges = core
        .pages
        .iter()
        .skip(1)
        .flatten()
        .flat_map(|line| page_text_line_fragments(&core.document, line))
        .filter_map(|fragment| fragment.source_span)
        .map(|span| span.unit_start()..span.unit_end())
        .filter(|span| !span.is_empty())
        .collect::<Vec<_>>();
    ranges.sort_unstable_by_key(|span| span.start);
    ranges.dedup_by(|next, previous| {
        if next.start > previous.end {
            return false;
        }
        previous.end = previous.end.max(next.end);
        true
    });
    ranges
}
