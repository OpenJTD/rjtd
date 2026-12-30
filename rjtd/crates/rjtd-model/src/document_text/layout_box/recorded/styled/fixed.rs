//! Fixed-line, double-bordered panels. A nominal-width wrap would move
//! anchored objects down a row when a small run precedes trailing spaces.
use super::*;

pub(super) fn project(
    m: &Context<'_>,
    rows: Rows<'_>,
    [x, y, w, h]: [u32; 4],
    id: u16,
    stroke: u32,
    gap: u32,
    fill: u32,
) -> Option<PlacedRows> {
    if rows.row != m.profile.lines
        || rows.leading.is_empty()
        || rows.leading.keys().any(|r| *r >= rows.row)
    {
        return None;
    }
    let mut y0 = 0u32;
    let mut tops = Vec::new();
    for row in 0..rows.row {
        tops.push(y0);
        y0 = y0.checked_add(rows.leading.get(&row).copied().unwrap_or(m.pitch))?;
    }
    if tops.last()?.checked_add(m.font)? > m.height {
        return None;
    }
    let mut plan = PlacedRows::default();
    for (child, row) in rows.children {
        plan.children.push((child, *tops.get(row as usize)?));
    }
    for p in rows.pieces {
        if p.grid_cell.is_some() {
            return None;
        }
        let top = *tops.get(p.row as usize)?;
        let baseline = if p.ruby { top } else { top + m.font * 7 / 8 };
        let mut x = p.x;
        let mut unit = p.unit;
        let mut last = None;
        for ch in p.text.chars() {
            let ink = if p.ruby {
                Ink {
                    size: p.font.floor() as u32,
                    color: 0,
                }
            } else {
                m.ink(unit)?
            };
            if ink.size == 0 || ink.size > m.font {
                return None;
            }
            let advance = if !p.ruby && ink.size > m.font / 2 {
                m.font
            } else {
                ink.size
            };
            if last == Some(ink) {
                plan.pieces.last_mut()?.text.push(ch);
            } else {
                plan.pieces.push(Positioned {
                    text: ch.to_string(),
                    unit,
                    ruby: p.ruby,
                    x,
                    y: baseline as f32 - ink.size as f32,
                    size: ink.size as f32,
                    advance: Some(advance),
                    color: Some(bgr(ink.color)),
                });
                last = Some(ink);
            }
            x += display_column_width(ch) as f32 * advance as f32 * 0.5;
            unit += ch.len_utf16();
        }
    }
    let inset = gap.checked_add(stroke)?;
    let inner_w = w.checked_sub(inset.checked_mul(2)?)?;
    let inner_h = h.checked_sub(2 * inset)?;
    if inner_w <= stroke || inner_h <= stroke {
        return None;
    }
    let bounds = [x + inset, y + inset, inner_w, inner_h].map(hundredth_millimeters_to_css_px);
    plan.decorations.push(FrameRectangle {
        effect: FrameEffect::Solid,
        id,
        bounds,
        radius: 0.,
        color: bgr(fill),
        stroke: None,
    });
    plan.decorations.push(FrameRectangle {
        effect: FrameEffect::Solid,
        id,
        bounds,
        radius: 0.,
        color: bgr(m.profile.color),
        stroke: Some(hundredth_millimeters_to_css_px(stroke)),
    });
    Some(plan)
}
