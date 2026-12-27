//! Indexed ruled rows can flow around a floating picture or a large initial.
//! Keep leading spaces on the near side of a picture when they fit. Do not
//! move ordinary words around an unverified gap.
use super::*;

struct Obstacle {
    top: u32,
    bottom: u32,
    left: u32,
    right: u32,
}

impl Obstacle {
    fn read(doc: &Document, sheet: &Sheet, a: &FrameAnchor) -> Option<Self> {
        let frame = frame_at(doc, a.id)?;
        let raw = frame.raw_bytes();
        let [x, y, w, h] = sheet.frame_bounds(frame, a)?;
        let margin = u32::from(frame.corner_radius());
        let (top, left) = match (
            read_be16_at(raw, 8)?,
            read_be16_at(raw, 46)?,
            read_be16_at(raw, 54)?,
        ) {
            (1, 1, 0x0100) if margin < w => (y, x.checked_sub(margin)?),
            // This inline frame reserves the line from its anchor, including
            // the horizontal space to the left of the enlarged initial.
            (2, 3, 0x01c0) if margin == 0 && read_be16_at(raw, 16)? == 1 => (a.y, a.x),
            _ => return None,
        };
        Some(Self {
            top,
            bottom: y + h,
            left,
            right: x + w + margin,
        })
    }
}

fn leading_spaces(text: &str, columns: usize) -> Option<usize> {
    let mut used = 0;
    for (index, ch) in text.chars().enumerate() {
        used += display_column_width(ch);
        if used > columns {
            return Some(index);
        }
        if !matches!(ch, ' ' | '　') {
            return None;
        }
    }
    None
}

fn opening(cell: &Slice, obstacles: &[Obstacle]) -> Option<(u32, u32)> {
    let slot = cell.slot;
    let end = slot.x + slot.width;
    let mut range: Option<(u32, u32)> = None;
    for rect in obstacles {
        if slot.top < rect.top
            || slot.top >= rect.bottom
            || rect.right <= slot.x
            || rect.left >= end
        {
            continue;
        }
        if rect.right >= end {
            return None;
        }
        range = Some(match range {
            None => (rect.left, rect.right),
            Some((x, r)) if x <= rect.right && r >= rect.left => {
                (x.min(rect.left), r.max(rect.right))
            }
            _ => return None,
        });
    }
    range
}

fn split_cell(
    doc: &Document,
    cell: &mut Slice,
    obstacles: &[Obstacle],
    grid: u16,
    width: u32,
) -> Option<Slice> {
    let (left, right) = opening(cell, obstacles)?;
    let gap = left.saturating_sub(cell.slot.x);
    let columns = (u64::from(gap) * u64::from(grid) / (2 * u64::from(width))) as usize;
    let para = paragraph_by_index(doc, cell.paragraph)?;
    let text = text_by_char_range(&paragraph_text(para), cell.start, cell.end);
    if text.trim().is_empty() {
        return None;
    }
    let count = leading_spaces(&text, columns)?;
    let split = cell.start.checked_add(count)?;
    let prefix = (count != 0).then_some(Slice {
        paragraph: cell.paragraph,
        start: cell.start,
        end: split,
        slot: RecordedSlot {
            width: gap,
            ..cell.slot
        },
    });
    cell.start = split;
    cell.slot.width -= right - cell.slot.x;
    cell.slot.x = right;
    prefix
}

pub(super) fn wrap(
    doc: &Document,
    sheet: &Sheet,
    anchors: &[FrameAnchor],
    pages: &mut [Vec<Slice>],
) {
    let Some(grid) = sheet.view_grid.filter(|_| sheet.body_width > 0) else {
        return;
    };
    let mut obstacles = BTreeMap::<usize, Vec<_>>::new();
    for anchor in anchors {
        if let Some(bounds) = Obstacle::read(doc, sheet, anchor) {
            obstacles.entry(anchor.page).or_default().push(bounds);
        }
    }
    for (page, rects) in obstacles {
        let cells = &mut pages[page - 1];
        for mut cell in std::mem::take(cells) {
            if let Some(prefix) = split_cell(doc, &mut cell, &rects, grid, sheet.body_width) {
                cells.push(prefix);
            }
            cells.push(cell);
        }
    }
}

#[test]
fn recorded_indexed_obstacles_preserve_only_fitting_leading_spaces() {
    assert_eq!(leading_spaces("    A", 3), Some(3));
    assert_eq!(leading_spaces("　　A", 3), Some(1));
    assert_eq!(leading_spaces("　 A", 3), Some(2));
    assert_eq!(leading_spaces("A", 0), Some(0));
    assert_eq!(leading_spaces(" A ", 3), None);
    assert_eq!(leading_spaces("   ", 3), None);
}
