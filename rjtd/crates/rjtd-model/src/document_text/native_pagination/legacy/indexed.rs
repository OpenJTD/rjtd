//! The indexed profile has an explicit quarter-cell grid and independent
//! horizontal and vertical scale runs. Keep the split in the page plan so
//! caret positions, SVG, and layer replay use the same advances.
use super::*;
use rjtd_core::document_text::{DocumentTextStyleResolver, DocumentTextStyleTypedValue::*};

#[derive(PartialEq, Eq)]
pub(super) struct Size {
    width: u16,
    pub(super) height: u16,
}

impl Size {
    pub(super) fn read(
        resolver: &DocumentTextStyleResolver,
        default: u16,
        start: usize,
        end: usize,
    ) -> Option<Self> {
        let value = |key| resolver.uniform_optional_value_in_range(start, end, key);
        let em = match value(2)? {
            None | Some(U16(0)) => default,
            Some(U16(n @ 1..=0xfffc)) => n,
            _ => return None,
        };
        let scale = |key| match value(key)? {
            None | Some(U8(0 | 100)) => Some(em),
            Some(U8(200)) => em.checked_mul(2),
            _ => None,
        };
        Some(Self {
            width: scale(4)?,
            height: scale(5)?,
        })
    }
}

struct Run {
    start: usize,
    end: usize,
    size: Size,
    columns: u64,
}

fn runs(
    doc: &Document,
    cell: &Slice,
    resolver: &DocumentTextStyleResolver,
    named: Option<&BTreeMap<u16, u16>>,
) -> Option<Vec<Run>> {
    let paragraph = paragraph_by_index(doc, cell.paragraph)?;
    let fragments = paragraph_line_fragments(paragraph, cell.paragraph, cell.start, cell.end);
    let mut parts: Vec<Run> = Vec::new();
    let mut cursor = cell.start;
    for fragment in resolved_style_fragments(doc, fragments, resolver) {
        let span = fragment.source_span?;
        if fragment.char_start != cursor || fragment.char_end <= cursor {
            return None;
        }
        let mut font = cell.slot.font;
        if let Some(styles) = named {
            match resolver.uniform_optional_value_in_range(span.unit_start(), span.unit_end(), 1)? {
                None | Some(U16(0 | 0xffff)) => {}
                Some(U16(id)) => font = *styles.get(&id)?,
                _ => return None,
            }
        }
        let size = Size::read(resolver, font, span.unit_start(), span.unit_end())?;
        let columns = text_display_column_width(&fragment.text) as u64;
        if let Some(last) = parts.last_mut()
            && last.size == size
        {
            last.end = fragment.char_end;
            last.columns += columns;
        } else {
            parts.push(Run {
                start: cursor,
                end: fragment.char_end,
                size,
                columns,
            });
        }
        cursor = fragment.char_end;
    }
    (cursor == cell.end).then_some(parts)
}

// A source cell can contain ordinary leading spaces followed by a
// named title. Only the styled span receives the larger advance.
pub(super) fn place_named(
    doc: &Document,
    cell: &Slice,
    row: &mut borders::RuleRow,
    grid: u16,
    resolver: &DocumentTextStyleResolver,
    styles: &BTreeMap<u16, u16>,
) -> Option<Vec<Slice>> {
    let parts = runs(doc, cell, resolver, Some(styles))?;
    row.height = row.height.max(parts.iter().map(|p| p.size.height).max()?);
    place(cell, row, grid, parts)
}

// For the stacked 0187 profile, the em increment in 1/1024 units
// predicts the paragraph indent and the visible grid independently.
pub(super) fn tracked(
    doc: &Document,
    resolver: &DocumentTextStyleResolver,
    line: &Slice,
    height: u16,
    tracking: u16,
) -> Option<Vec<Slice>> {
    let parts = runs(doc, line, resolver, None)?;
    let mut at = 0u32;
    let mut out = Vec::new();
    let baseline = line.slot.top.checked_add(u32::from(height) * 7 / 8)?;
    for part in parts {
        let mut slot = line.slot;
        let step = (u32::from(part.size.width) * (1024 + u32::from(tracking)) + 512) / 1024;
        slot.kind = SlotKind::Tracked;
        slot.font = part.size.height;
        slot.advance = Some(u16::try_from(step).ok()?);
        slot.x = slot.x.checked_add(at / 2)?;
        slot.top = baseline.checked_sub(u32::from(slot.font))?;
        at = at.checked_add(u32::try_from(part.columns).ok()?.checked_mul(step)?)?;
        if at > 2 * line.slot.width {
            return None;
        }
        slot.width = (line.slot.x + at.div_ceil(2)).checked_sub(slot.x)?;
        out.push(Slice {
            paragraph: line.paragraph,
            start: part.start,
            end: part.end,
            slot,
        });
    }
    Some(out)
}

fn place(cell: &Slice, row: &borders::RuleRow, grid: u16, parts: Vec<Run>) -> Option<Vec<Slice>> {
    let nominal: u64 = parts
        .iter()
        .map(|p| p.columns * u64::from(p.size.width))
        .sum();
    let width = u64::from(cell.slot.width);
    let body = u64::from(row.width);
    let base = u64::from(grid) * u64::from(cell.slot.font);
    if nominal == 0 || base == 0 {
        return None;
    }
    // Fit a line that exceeds the grid without reducing its vertical height.
    let fits = nominal.checked_mul(2 * body)? <= width * base;
    let mut at = 0_u64;
    let mut result = Vec::with_capacity(parts.len());
    for part in parts {
        if part.size.height > row.height {
            return None;
        }
        let em = u64::from(part.size.width);
        let advance = if fits {
            (em * 4 * body + base / 2) / base
        } else {
            (em * 2 * width) / nominal
        };
        let advance = advance.min((2 * width - at).checked_div(part.columns)?);
        if advance == 0 {
            return None;
        }
        let mut slot = cell.slot;
        slot.x += u32::try_from(at / 2).ok()?;
        slot.top = row
            .top
            .checked_add(u32::from(row.height) * 7 / 8)?
            .checked_sub(u32::from(part.size.height))?;
        slot.font = part.size.height;
        slot.advance = Some(u16::try_from(advance).ok()?);
        at += advance * part.columns;
        slot.width = (cell.slot.x + u32::try_from(at.div_ceil(2)).ok()?).checked_sub(slot.x)?;
        result.push(Slice {
            paragraph: cell.paragraph,
            start: part.start,
            end: part.end,
            slot,
        });
    }
    Some(result)
}

pub(super) fn refine(
    doc: &Document,
    sheet: &Sheet,
    rules: &borders::SheetRules,
    pages: &mut [Vec<Slice>],
) {
    let (Some(resolver), Some(grid)) = (
        crate::document_text_text_style::document_text_style_resolver(doc),
        sheet.view_grid,
    ) else {
        return;
    };
    let mut rows = rules.rows.iter().peekable();
    for (j, page) in pages.iter_mut().enumerate() {
        let mut refined = Vec::with_capacity(page.len());
        for cell in std::mem::take(page) {
            while rows
                .peek()
                .is_some_and(|row| (row.page, row.top) < (j + 1, cell.slot.top))
            {
                rows.next();
            }
            if let Some(row) = rows.peek()
                && (row.page, row.top) == (j + 1, cell.slot.top)
                && let Some(runs) = runs(doc, &cell, &resolver, None)
                && let Some(parts) = place(&cell, row, grid, runs)
            {
                refined.extend(parts);
            } else {
                refined.push(cell);
            }
        }
        *page = refined;
    }
}
