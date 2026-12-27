//! Project physical source lines only when their text and page ranges agree.
//! These older layout profiles do not establish decoded geometry.
mod borders;
mod columns;
pub(crate) use columns::RecordedColumn;
mod figures;
mod flow;
mod headers;
mod indexed;
mod metrics;
mod obstacles;
mod paired;
mod pictures;
use pictures::RecordedPictures;
mod reports;
mod ruled;
mod spacing;
use super::source::{
    NativeSourceTextRun, char_offset_at_utf16_unit, native_page_source_intervals,
    native_page_source_runs, source_runs,
};
use crate::document_text_text_style::document_view_style_payload;
use crate::*;

// These layout profiles use binary searches on physical offsets. The text
// decoder can follow an interleaved allocation even when layout cannot.
fn ordered_qlst_spans(
    bytes: &[u8],
) -> Option<Vec<rjtd_core::document_text::DocumentTextSourceSpan>> {
    let spans = rjtd_core::document_text::document_text_qlst_spans(bytes)?;
    spans.is_sorted_by_key(|s| s.unit_start()).then_some(spans)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotKind {
    Flow,
    Ruled,
    SavedRow,
    ReflowedRow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RecordedSlot {
    x: u32,
    top: u32,
    width: u32,
    font: u16,
    kind: SlotKind,
    advance: Option<u16>,
}

impl RecordedSlot {
    const GRID: &'static str = "legacy-ruled-sheet-candidate";
    const FLOW: &'static str = "legacy-source-line-candidate";

    pub(crate) fn basis(self) -> &'static str {
        match self.kind {
            SlotKind::Ruled => Self::GRID,
            SlotKind::Flow => Self::FLOW,
            SlotKind::SavedRow => "indexed-report-row-candidate",
            SlotKind::ReflowedRow => "report-row-reflow-candidate",
        }
    }

    pub(crate) fn has_grid_advance(self) -> bool {
        self.advance.is_some()
    }

    pub(crate) fn advance_px(self, font_size: f32) -> f32 {
        self.advance
            .map_or(font_size, |n| hundredth_millimeters_to_css_px(u32::from(n)))
    }

    pub(crate) fn placement(self) -> PageLayerTextPlacement {
        let y = f64::from(hundredth_millimeters_to_css_px(self.top));
        PageLayerTextPlacement {
            x: f64::from(hundredth_millimeters_to_css_px(self.x)),
            y,
            baseline: y + f64::from(APP_FONT_SIZE_PX),
        }
    }

    pub(crate) fn distance(self, x: f64, y: f64) -> f64 {
        let origin = self.placement();
        let right = origin.x + f64::from(hundredth_millimeters_to_css_px(self.width));
        let bottom = origin.y + f64::from(hundredth_millimeters_to_css_px(u32::from(self.font)));
        (x - x.clamp(origin.x, right)).hypot(y - y.clamp(origin.y, bottom))
    }

    pub(crate) fn font_size(self, text: &str) -> DocumentTextFontSize {
        let em = hundredth_millimeters_to_css_px(u32::from(self.font));
        if self.advance.is_some() {
            return DocumentTextFontSize {
                px: em,
                basis: "indexed-cell-scale-candidate",
            };
        }
        let width = hundredth_millimeters_to_css_px(self.width);
        let columns = text_display_column_width(text).max(1) as f32;
        DocumentTextFontSize {
            px: em.min(width * 2.0 / columns),
            basis: if self.kind == SlotKind::Ruled {
                "ruled-sheet-fit-candidate"
            } else {
                "source-line-fit-candidate"
            },
        }
    }
}

struct Slice {
    paragraph: usize,
    start: usize,
    end: usize,
    slot: RecordedSlot,
}

type PageBoxes = BTreeMap<usize, LayoutBoxTextProjection>;

#[derive(Debug, Clone)]
pub(crate) struct RecordedLayout {
    original: PageLayout,
    boxes: Option<PageBoxes>,
    pictures: RecordedPictures,
    figures: figures::PageFigures,
    rules: Option<borders::Rules>,
}

impl DocumentCore {
    pub(crate) fn clear_recorded_layout(&mut self) {
        if let Some(recorded) = self.recorded_layout.take() {
            self.page_layout = recorded.original;
        }
    }

    pub(crate) fn has_recorded_boxes(&self) -> bool {
        self.recorded_layout
            .as_ref()
            .is_some_and(|r| r.boxes.is_some())
    }

    pub(crate) fn page_box_text(
        &self,
        layout: PageLayout,
        page: usize,
    ) -> Option<std::borrow::Cow<'_, LayoutBoxTextProjection>> {
        if let Some(boxes) = self.recorded_layout.as_ref().and_then(|r| r.boxes.as_ref()) {
            // No entry means no text boxes on this page, including blank pages.
            return boxes.get(&page).map(std::borrow::Cow::Borrowed);
        }
        layout_box_text_projection(&self.document, layout, page).map(std::borrow::Cow::Owned)
    }
}

pub(crate) struct RecordedPages {
    boxes: Option<PageBoxes>,
    pictures: RecordedPictures,
    figures: figures::PageFigures,
    rules: Option<borders::Rules>,
    layout: PageLayout,
    pages: Vec<Vec<Slice>>,
}

impl RecordedPages {
    pub(crate) fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub(crate) fn line_count(&self) -> usize {
        let text = self.pages.iter().map(Vec::len).sum::<usize>();
        let boxes = self
            .boxes
            .iter()
            .flat_map(|b| b.values())
            .map(|b| b.slots.len())
            .sum::<usize>();
        text.saturating_add(boxes)
    }

    pub(crate) fn apply(self, core: &mut DocumentCore) {
        let paragraphs = document_paragraph_texts(&core.document);
        core.pages = self
            .pages
            .into_iter()
            .map(|slices| {
                slices
                    .into_iter()
                    .map(|slice| {
                        let text = text_by_char_range(
                            &paragraphs[slice.paragraph].1,
                            slice.start,
                            slice.end,
                        );
                        let mut line =
                            PageTextLine::new(text, Some(slice.paragraph), slice.start, slice.end);
                        line.recorded_slot = Some(slice.slot);
                        line
                    })
                    .collect()
            })
            .collect();
        core.clear_recorded_layout();
        core.recorded_layout = Some(RecordedLayout {
            original: core.page_layout,
            boxes: self.boxes,
            pictures: self.pictures,
            figures: self.figures,
            rules: self.rules,
        });
        core.page_layout = self.layout;
    }
}

fn frame_at(doc: &Document, id: u16) -> Option<&ObjectFrameRecordCandidate> {
    let frame = doc.object_frame_records().get(usize::from(id))?;
    if frame.object_id() != id || frame.row_index() != usize::from(id) {
        return None;
    }
    checked_frame(frame)
}

fn checked_frame(frame: &ObjectFrameRecordCandidate) -> Option<&ObjectFrameRecordCandidate> {
    if read_be16_at(frame.raw_bytes(), 26)? != 0 || read_be16_at(frame.raw_bytes(), 30)? != 0 {
        return None;
    }
    frame_record(frame)
}

fn frame_record(frame: &ObjectFrameRecordCandidate) -> Option<&ObjectFrameRecordCandidate> {
    (frame.record_kind() == 0x102
        && frame.declared_record_bytes() == 56
        && frame.record_len() == 60
        && matches!(read_be16_at(frame.raw_bytes(), 8)?, 1 | 2 | 4)
        && read_be16_at(frame.raw_bytes(), 10)? == 0
        && frame.width() != 0
        && frame.height() != 0
        && [34, 38]
            .into_iter()
            .all(|i| read_be16_at(frame.raw_bytes(), i) == Some(0)))
    .then_some(frame)
}

struct Sheet {
    paper_width: u32,
    layout: PageLayout,
    columns: usize,
    left: u32,
    top: u32,
    body_width: u32,
    body_height: u32,
    gap: u32,
    font: u16,
    pitch: u32,
    view_grid: Option<u16>,
}

impl Sheet {
    fn frame_bounds(
        &self,
        frame: &ObjectFrameRecordCandidate,
        a: &FrameAnchor,
    ) -> Option<[u32; 4]> {
        let width = u32::from(frame.width());
        let height = u32::from(frame.height());
        let (left, top) = match read_be16_at(frame.raw_bytes(), 16)? {
            0 if self.columns == 2 && width <= self.column_width()? => (a.x, a.y),
            1 if self.columns == 2
                && self.view_grid.is_some()
                && read_be16_at(frame.raw_bytes(), 22)? == 0
                && u32::from(frame.x()).checked_add(width)? <= self.column_width()? =>
            {
                (a.x, a.y)
            }
            1 if self.columns == 1 => match read_be16_at(frame.raw_bytes(), 22)? {
                0 => (a.x, a.y),
                1 if frame.x() == 0 && a.x == self.left => {
                    (a.x + self.body_width.checked_sub(width)? / 2, a.y)
                }
                _ => return None,
            },
            2 if self.columns == 1 => match read_be16_at(frame.raw_bytes(), 22)? {
                0 => (0, 0),
                1 if frame.x() == 0 => (self.paper_width.checked_sub(width)? / 2, 0),
                _ => return None,
            },
            _ => return None,
        };
        let x = left.checked_add(u32::from(frame.x()))?;
        let y = top.checked_add(u32::from(frame.y()))?;
        if hundredth_millimeters_to_css_px(x.checked_add(width)?) > self.layout.width_px()
            || hundredth_millimeters_to_css_px(y.checked_add(height)?) > self.layout.height_px()
        {
            return None;
        }
        Some([x, y, width, height])
    }

    fn column_width(&self) -> Option<u32> {
        let available = self
            .body_width
            .checked_sub(self.gap * (self.columns as u32 - 1))?
            / self.columns as u32;
        (available > 0).then_some(available)
    }

    fn read(doc: &Document) -> Option<Self> {
        let line = raw_stream_bytes(doc, "/LineMark")?;
        let paper = raw_stream_bytes(doc, "/PaperMark")?;
        let mark = raw_stream_bytes(doc, "/PageMark")?;
        let view = document_view_style_payload(doc, 0x1001)?;
        let margins = document_view_style_payload(doc, 0x1002)?;
        let mask = read_be16_at(margins, 0)?;
        // Check both the view and paper profile. PaperMark alone cannot
        // distinguish the two-panel sheet from the four-column sheet.
        let columns = match (
            read_be16_at(line, 0)?,
            read_be32_at(paper, 16)?,
            view.len(),
            mask,
            margins.len(),
        ) {
            (0x0906 | 0x0908, 0x10010, 258 | 266, 0xf8, 34)
            | (0x0908, 0x10010, 258, 0xb8 | 0xd8, 32) => 1,
            (0x0909 | 0x0914, 0x10010, 258, 0xf8, 34) if margins.get(12) == Some(&0x40) => 1,
            (0x0908, 0x10010, 258, 0xd8, 36)
                if margins.get(10..15) == Some(&[0x41, 0, 0, 0, 0]) =>
            {
                1
            }
            (0x0902, 0x20010, 267, 0xf8, 35) if margins.get(12..14) == Some(&[0x42, 1]) => 2,
            (0x0909, 0x20010, 267, 0x78, 33) => 2,
            (0x0909, 0x20010, 267, 0xf8, 35) => 4,
            _ => return None,
        };
        let (width, height) = doc.page_size_mm100_candidate()?;
        if (width > height) != (columns > 1) {
            return None;
        }
        if view.len() != 258
            && page_size_mm100_from_encoded_shift8(read_be32_at(view, 2)?, read_be32_at(view, 6)?)?
                != (width, height)
        {
            return None;
        }
        let edges = match mask {
            0xf8 | 0x78 | 0xd8 => page_margins_mm100_at(margins, 2)?,
            // Top and bottom with equal left/right insets.
            0xb8 => [
                read_be16_at(margins, 6)?,
                read_be16_at(margins, 6)?,
                read_be16_at(margins, 2)?,
                read_be16_at(margins, 4)?,
            ],
            _ => return None,
        };
        let [left, right, top, bottom] = edges.map(u32::from);
        let mut layout = page_layout_from_size_mm100((width, height));
        layout.source_margins = Some(edges.map(|v| hundredth_millimeters_to_css_px(u32::from(v))));
        let font = doc.default_font_size_mm100_candidate()?;
        let pitch = u32::from(font) + u32::from(read_be16_at(mark, 40)?);
        if read_be16_at(mark, 50)? != font || u32::from(read_be16_at(mark, 54)?) != pitch {
            return None;
        }
        // In the fixed-width 0082 profile the half-width count
        // independently predicts the 008f grid in quarter-width units.
        let view_grid = match document_view_style_payload(doc, 0x100b) {
            Some([0x82, _, _, hi, lo, 0, 4, 0, 0, 0, 8]) => {
                u16::from_be_bytes([*hi, *lo]).checked_mul(2)
            }
            _ => None,
        };
        let body_width = width.checked_sub(left + right)?;
        // The 0078 profile omits the explicit gutter. Its repeated 02bc
        // values also occur on single-column pages. When the author saved
        // a half-width count, use two nominal text widths instead.
        let gap = match (columns, document_view_style_payload(doc, 0x100b)) {
            (2, _) if mask == 0xf8 => u32::from(read_be16_at(margins, 10)?),
            (2, Some([0xc2, _, _, 1, hi, lo, 0, 4, 0, 0, 0, 8])) => {
                let count = u32::from(u16::from_be_bytes([*hi, *lo]));
                body_width.checked_sub(count * u32::from(font))?
            }
            (2, _) => u32::from(read_be16_at(margins, 14)?),
            _ => u32::from(read_be16_at(margins, 10)?),
        };
        Some(Self {
            paper_width: width,
            view_grid,
            layout,
            columns,
            left,
            top,
            body_width,
            body_height: height.checked_sub(top + bottom)?,
            gap,
            font,
            pitch,
        })
    }
}

pub(crate) enum SavedPlan {
    Sheets(Box<RecordedPages>),
    Columns(columns::ColumnPages),
}

impl SavedPlan {
    pub(crate) fn page_count(&self) -> usize {
        match self {
            Self::Sheets(sheet) => sheet.page_count(),
            Self::Columns(plan) => plan.pages.len(),
        }
    }

    pub(crate) fn line_count(&self) -> usize {
        match self {
            Self::Sheets(sheet) => sheet.line_count(),
            Self::Columns(plan) => plan.pages.iter().map(Vec::len).sum(),
        }
    }

    pub(crate) fn apply(self, core: &mut DocumentCore) {
        match self {
            Self::Sheets(sheet) => sheet.apply(core),
            Self::Columns(plan) => plan.apply(core),
        }
    }
}

pub(crate) fn legacy_pages(doc: &Document, mode: WritingMode) -> Option<SavedPlan> {
    if mode.is_vertical() {
        return columns::project(doc).map(SavedPlan::Columns);
    }
    horizontal_pages(doc).map(|p| SavedPlan::Sheets(Box::new(p)))
}

fn horizontal_pages(doc: &Document) -> Option<RecordedPages> {
    if matches!(
        document_view_style_payload(doc, 0x1001)?,
        [0x40, 8, 4, 1, 0, ..]
    ) {
        return reports::project(doc);
    }
    let sheet = Sheet::read(doc)?;
    let flow = doc.document_text_flow()?;
    let bytes = raw_stream_bytes(doc, "/DocumentText")?;
    if bytes.get(20..28)? != b"TextV.01" {
        return flow::project(doc, &sheet);
    }
    if (read_be32_at(bytes, 28)? as usize).checked_add(16)? != flow.source_span().unit_end() {
        return None;
    }
    let has_grid = flow
        .events()
        .iter()
        .any(|e| e.table_row_header_fields(0).is_some());
    if sheet.columns == 4
        || (has_grid && !flow.events().iter().any(|e| e.record_class() == Some(0)))
    {
        return ruled::project(doc, &sheet);
    }
    flow::project(doc, &sheet)
}

// The end of a slice at a seam lies before the preceding style tail.
// The next slice starts at the first unit of the following payload.
fn physical_rows(
    rows: &mut [ShanaiLanLineMarkInterval],
    spans: &[rjtd_core::document_text::DocumentTextSourceSpan],
) -> Option<()> {
    use rjtd_core::layout_mark::line_mark::BASE_UNIT;
    let physical = |mut n: usize, is_end: bool| {
        n = n.checked_sub(BASE_UNIT)?;
        for span in spans {
            let count = span.unit_end() - span.unit_start();
            if n < count || (is_end && n == count) {
                return Some(span.unit_start() + n);
            }
            n -= count;
        }
        None
    };
    for row in rows {
        row.unit_start = physical(row.unit_start, false)?;
        row.unit_end = physical(row.unit_end, true)?;
    }
    Some(())
}
