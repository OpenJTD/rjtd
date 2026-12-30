//! Short labels and picture-backed text with explicit frame-local styles.
use super::*;

pub(super) fn oval(m: &Context<'_>, rows: Rows<'_>) -> Option<PlacedRows> {
    let [piece] = rows.pieces.as_slice() else {
        return None;
    };
    if piece.row != 0
        || piece.ruby
        || piece.grid_cell.is_some()
        || !rows.children.is_empty()
        || m.profile.lines != 2
        || piece.text.trim().is_empty()
    {
        return None;
    }
    let size = m.ink(piece.unit)?.size;
    let end = piece.unit.checked_add(piece.text.encode_utf16().count())?;
    if size > m.font || !(piece.unit..end).all(|u| m.ink(u) == Some(Ink { size, color: 0 })) {
        return None;
    }
    let cols = u32::try_from(text_display_column_width(piece.text)).ok()?;
    if cols > m.profile.columns || cols + 1 < m.profile.columns {
        return None;
    }
    let advance = m.width.checked_mul(2)?.checked_div(cols)?;
    let mut plan = PlacedRows::default();
    plan.pieces.push(Positioned {
        text: piece.text.to_owned(),
        unit: piece.unit,
        ruby: false,
        x: 0.,
        y: m.height.checked_sub(size)? as f32 * 0.5,
        size: size as f32,
        advance: Some(advance),
        color: Some("#ffffff".to_owned()),
    });
    Some(plan)
}

// The anchor occupies the first row. Style 0005 scales the vertical em;
// the 6009 gap is added once per visual row. Preserve spaces and their
// source units when wrapping a long list of names.
pub(super) fn tracked(m: &Context<'_>, rows: Rows<'_>) -> Option<PlacedRows> {
    use rjtd_core::document_text::DocumentTextStyleTypedValue::U8;
    let &[(id, 0)] = rows.children.as_slice() else {
        return None;
    };
    if m.profile.lines == 0
        || rows.pieces.first()?.row != 1
        || rows.pieces.iter().any(|p| p.ruby || p.grid_cell.is_some())
    {
        return None;
    }
    let mut plan = PlacedRows::default();
    plan.children.push((id, 0));
    let gap = m.pitch.checked_sub(m.font)?;
    let grid = 2 * m.width / m.profile.columns;
    let mut y = m.pitch;
    let mut x2 = 0;
    let mut row = 1;
    let mut height = 0;
    for p in rows.pieces {
        // Distinct pieces need not occupy contiguous source units.
        let mut last = None;
        if p.row != row {
            if p.row != row + 1 {
                return None;
            }
            y = y.checked_add(height + gap)?;
            x2 = 0;
            row = p.row;
            height = 0;
        }
        let mut unit = p.unit;
        for c in p.text.chars() {
            let source = m.start.checked_add(unit)?;
            let style = |key| {
                m.styles
                    .uniform_optional_value_in_range(source, source + 1, key)
            };
            if style(4)? != Some(U8(100)) || style(5)? != Some(U8(150)) {
                return None;
            }
            let ink = m.ink(unit)?;
            let size = (ink.size * 3).div_ceil(2);
            let advance = if c.is_whitespace() {
                (ink.size * 1415 + 512) / 1024
            } else {
                grid
            };
            let width = advance.checked_mul(display_column_width(c) as u32)?;
            if width == 0 || width > m.width * 2 {
                return None;
            }
            if x2 + width > m.width * 2 {
                y = y.checked_add(height + gap)?;
                x2 = 0;
                last = None;
                height = 0;
            }
            if size > m.height.checked_sub(y)? || height != 0 && size != height {
                return None;
            }
            height = size;
            let key = (ink, advance);
            if last == Some(key) {
                plan.pieces.last_mut()?.text.push(c);
            } else {
                plan.pieces.push(Positioned {
                    text: c.to_string(),
                    unit,
                    ruby: false,
                    x: x2 as f32 * 0.5,
                    y: y as f32 - size as f32 * 0.125,
                    size: size as f32,
                    advance: Some(advance),
                    color: Some(bgr(ink.color)),
                });
                last = Some(key);
            }
            x2 += width;
            unit += c.len_utf16();
        }
    }
    Some(plan)
}
