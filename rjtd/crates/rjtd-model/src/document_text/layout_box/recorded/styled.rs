//! A bounded 0401 decoration and a complete frame-local style stream must
//! agree. Use the ordinary text projection for other profiles.
use super::*;
use rjtd_core::document_text::DocumentTextStyleTypedValue::{U16, U32};
mod fixed;
mod flow;
mod labels;

#[derive(Clone, Copy)]
enum Decoration {
    Band(u32),
    Oval,
    Tracked,
    Panel { stroke: u32, gap: u32, fill: u32 },
    Outline { radius: u32, stroke: u32, gap: u32 },
    Label { stroke: u32 },
}

#[derive(Clone, Copy)]
pub(super) struct Profile {
    columns: u32,
    lines: u32,
    color: u32,
    shape: Decoration,
}

impl Profile {
    pub(super) fn read(
        tail: &[u8],
        columns: Option<u16>,
        lines: Option<(u8, u16)>,
        font_style: &[u8],
    ) -> Option<Self> {
        if tail.len() != 100 || read_be32_at(tail, 4)? != 150 {
            return None;
        }
        let stroke = read_be32_at(tail, 8)?;
        let flags = tail.get(68..88)?;
        let (mode, lines) = lines?;
        let (shape, color) = match flags {
            [
                0,
                1,
                0,
                0,
                0,
                15,
                1,
                0,
                0,
                15,
                15,
                0,
                0,
                0,
                0,
                1,
                0,
                0,
                0,
                1,
            ] if mode == 2
                && read_be32_at(tail, 92)? == 1
                && read_be32_at(tail, 24)? == read_be32_at(tail, 96)?
                && font_style.len() == 73
                && font_style[2] == 0xf7
                && read_be32_at(font_style, 46)? == 0x00ffffff =>
            {
                (Decoration::Oval, read_be32_at(tail, 96)?)
            }
            [0, 0, 0, 0, 0, 15, 1, 0, 0, 1, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0]
                if mode == 2
                    && font_style.len() == 75
                    && font_style[2] == 0xff
                    && read_be16_at(font_style, 21)? == 0x187
                    && read_be32_at(tail, 92)? == 0 =>
            {
                (Decoration::Tracked, 0)
            }
            [0, 1, 0, 0, 0, 15, 1, 0, 0, 3, 15, 0, 0, 0, 0, 1, 0, 0, 0, 1]
                if stroke > 0 && read_be32_at(tail, 92)? == 1 =>
            {
                let fill = read_be32_at(tail, 96)?;
                if fill > 0xffffff {
                    return None;
                }
                (
                    Decoration::Panel {
                        stroke,
                        gap: read_be32_at(tail, 4)?,
                        fill,
                    },
                    read_be32_at(tail, 24)?,
                )
            }
            [0, 1, 0, 0, 1, 0, 1, 1, 0, 1, 15, 1, 0, 0, 0, 1, 0, 0, 0, 1]
                if tail.get(92..)? == [0, 0, 0, 1, 0, 255, 255, 255]
                    && read_be32_at(tail, 20)? == 0 =>
            {
                let h = (read_be32_at(tail, 16)? as i32).checked_neg()?;
                (
                    Decoration::Band(u32::try_from(h).ok()?),
                    read_be32_at(tail, 28)?,
                )
            }
            [0, 0, 0, 0, 1, 15, 1, 0, 0, 6, 15, 0, 0, 0, 0, 1, 0, 0, 0, 0] if stroke > 0 => {
                let radius = read_be32_at(tail, 12)?.checked_add(read_be32_at(tail, 16)?)?;
                (
                    Decoration::Outline {
                        radius,
                        stroke,
                        gap: read_be32_at(tail, 4)?,
                    },
                    read_be32_at(tail, 24)?,
                )
            }
            [
                0,
                0,
                0,
                0,
                0,
                15,
                1,
                0,
                0,
                13,
                15,
                0,
                0,
                0,
                0,
                1,
                0,
                0,
                0,
                0,
            ] if stroke > 0 => (Decoration::Label { stroke }, read_be32_at(tail, 24)?),
            _ => return None,
        };
        if (mode == 2)
            != matches!(
                shape,
                Decoration::Panel { .. } | Decoration::Oval | Decoration::Tracked
            )
        {
            return None;
        }
        let columns = u32::from(columns?);
        (columns > 0 && color < 0x00ff_ffff).then_some(Self {
            columns,
            lines: u32::from(lines),
            shape,
            color,
        })
    }

    // The corner treatment is a print approximation. The frame box itself
    // always bounds both the fill and the outer edge of the stroke.
    fn rectangle(self, id: u16, [x, y, w, h]: [u32; 4]) -> Option<FrameRectangle> {
        let (height, radius, stroke) = match self.shape {
            // SVG uses the same radius on both axes and clamps each
            // one independently at half the corresponding box extent.
            Decoration::Oval if w >= h => (h, w / 2, 0),
            Decoration::Panel { stroke, .. } => (h, 0, stroke.checked_mul(2)?),
            Decoration::Band(n) if n > 0 && n < h => (n, 0, 0),
            Decoration::Label { stroke } if h <= w => (h, h / 2, stroke),
            Decoration::Outline { radius, stroke, .. } if radius <= h.min(w) / 2 => {
                (h, radius, stroke)
            }
            _ => return None,
        };
        if stroke >= w.min(height) {
            return None;
        }
        let px = hundredth_millimeters_to_css_px;
        Some(FrameRectangle {
            effect: FrameEffect::Solid,
            id,
            bounds: [
                px(x) + px(stroke) / 2.0,
                px(y) + px(stroke) / 2.0,
                px(w - stroke),
                px(height - stroke),
            ],
            radius: px(radius),
            color: bgr(self.color),
            stroke: (stroke != 0).then(|| px(stroke)),
        })
    }
}

pub(super) fn bgr(color: u32) -> String {
    let [r, g, b, _] = color.to_le_bytes();
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Ink {
    size: u32,
    color: u32,
}

struct Context<'a> {
    start: usize,
    width: u32,
    height: u32,
    font: u32,
    pitch: u32,
    profile: Profile,
    body_pitch: Option<u32>,
    right_inset: u32,
    styles: &'a DocumentTextStyleResolver,
}

impl Context<'_> {
    fn ink(&self, unit: usize) -> Option<Ink> {
        let source = self.start.checked_add(unit)?;
        let value = |key| {
            self.styles
                .uniform_optional_value_in_range(source, source + 1, key)
        };
        let size = match value(2)? {
            None | Some(U16(0)) => self.font,
            Some(U16(n @ 1..=0xfffc)) => u32::from(n),
            _ => return None,
        };
        let color = match value(15)? {
            None | Some(U32(0xffff_ffff)) => 0,
            Some(U32(n @ 0..=0xffffff)) => n,
            _ => return None,
        };
        Some(Ink { size, color })
    }

    fn ruled(&self, doc: &Document, rows: Rows<'_>) -> Option<PlacedRows> {
        let Decoration::Band(band) = self.profile.shape else {
            return None;
        };
        let first = rows.pieces.first()?;
        let head = self.ink(first.unit)?;
        let extra = head.size.checked_sub(self.font)?;
        if first.row != 0 || head.color != 0xffffff || head.size > band {
            return None;
        }
        let y = |row: u32| {
            row.checked_mul(self.pitch)?
                .checked_add(if row > 0 { extra } else { 0 })
        };
        let mut plan = PlacedRows::default();
        let mut pictures = flow::Pictures::default();
        for (id, row) in rows.children {
            let top = y(row)?;
            pictures.reserve(doc, id, top, self.width)?;
            plan.children.push((id, top));
        }
        for p in rows.pieces {
            let mut offset = p.unit;
            let mut paint = None;
            for ch in p.text.chars() {
                let ink = self.ink(offset)?;
                if !ch.is_whitespace() && paint.replace(ink).is_some_and(|i| i != ink) {
                    return None;
                }
                offset += ch.len_utf16();
            }
            let ink = paint?;
            let top = y(p.row)?;
            if p.ruby || p.row > 0 && (ink.size != self.font || ink.color == 0xffffff) {
                return None;
            }
            let (x, advance) = if p.row == 0 && p.grid_cell.is_none() {
                (0, ink.size)
            } else {
                let (grid, a, b) = p.grid_cell?;
                if u32::from(grid) != self.profile.columns * 2 || a >= b {
                    return None;
                }
                // The stored cell endpoints are quarter-em units. Round a
                // half-em once, before deriving the two edges of a cell.
                let half = (self.width + self.profile.columns / 2) / (self.profile.columns + 1);
                let start = u32::from(a).checked_mul(half)? / 2;
                let end = (u32::from(b).checked_mul(half)? / 2).min(self.width);
                let (left, available) = pictures.opening(start, end, top, ink.size)?;
                let cols = u32::try_from(text_display_column_width(p.text)).ok()?;
                // A leading blank can straddle the end of the picture's
                // clear space. Only the blank may occupy that interval.
                let prefix = if left > start {
                    let ch = p.text.chars().next()?;
                    if ch.is_whitespace() {
                        display_column_width(ch) as u32
                    } else {
                        0
                    }
                } else {
                    0
                };
                let advance =
                    (2 * half).min((2 * available).checked_div(cols.checked_sub(prefix)?)?);
                let x = left.checked_sub(prefix * advance / 2)?.max(start);
                (x, advance)
            };
            plan.pieces.push(Positioned {
                text: p.text.to_owned(),
                unit: p.unit,
                ruby: false,
                x: x as f32,
                y: top as f32 - ink.size as f32 * 0.125,
                size: ink.size as f32,
                advance: Some(advance),
                color: Some(bgr(ink.color)),
            });
        }
        Some(plan)
    }
}

pub(super) fn project(
    doc: &Document,
    source: &BoxSource<'_>,
    flow: &DocumentTextFlow,
    styles: &DocumentTextStyleResolver,
    bounds: [u32; 4],
) -> Option<PlacedRows> {
    let m = source.metrics;
    let profile = m.profile?;
    let [top, bottom, left, right] = m.inset;
    let [_, _, w, h] = bounds;
    let width = w.checked_sub(left + right)?;
    let height = h.checked_sub(top + bottom)?;
    if m.vertical
        || read_be16_at(source.frame.raw_bytes(), 54)? != 0x0180
        || !matches!(
            profile.shape,
            Decoration::Label { .. } | Decoration::Oval | Decoration::Tracked
        ) && height / m.pitch != profile.lines
    {
        return None;
    }
    let context = Context {
        body_pitch: flow::body_pitch(doc, flow, m, profile, width),
        right_inset: right,
        start: source.start,
        width,
        height,
        font: m.font,
        pitch: m.pitch,
        profile,
        styles,
    };
    let mut plan = if matches!(profile.shape, Decoration::Oval | Decoration::Tracked) {
        let rows = Rows::collect(flow, width, m, true)?;
        match profile.shape {
            Decoration::Oval => labels::oval(&context, rows)?,
            Decoration::Tracked => labels::tracked(&context, rows)?,
            _ => return None,
        }
    } else if let Decoration::Panel { stroke, gap, fill } = profile.shape {
        fixed::project(
            &context,
            Rows::collect(flow, width, m, true)?,
            bounds,
            source.frame.object_id(),
            stroke,
            gap,
            fill,
        )?
    } else if flow
        .events()
        .iter()
        .any(|e| e.table_row_header_fields(0).is_some())
    {
        context.ruled(doc, Rows::collect(flow, width, m, false)?)?
    } else {
        flow::compose(doc, &context, flow)?
    };
    // Preserve all visible text or discard this optional refinement.
    let source_chars = flow
        .events()
        .iter()
        .filter(|e| {
            matches!(
                e.kind(),
                DocumentTextFlowKind::Text | DocumentTextFlowKind::Inline
            )
        })
        .flat_map(|e| e.text().chars())
        .filter(|c| !c.is_whitespace());
    if !source_chars.eq(plan
        .pieces
        .iter()
        .filter(|p| !p.ruby)
        .flat_map(|p| p.text.chars())
        .filter(|c| !c.is_whitespace()))
    {
        return None;
    }
    for p in &plan.pieces {
        if p.x < 0.0
            || p.y < -(top as f32)
            || p.y + p.size > height as f32 + 0.1
            || p.advance? == 0
            || p.x + text_display_column_width(&p.text) as f32 * p.advance? as f32 * 0.5
                > p.right_limit(width, right, plan.spaced_body) + 0.1
        {
            return None;
        }
        if p.color.as_deref() == Some("#ffffff")
            && !matches!(profile.shape, Decoration::Oval)
            && !matches!(profile.shape, Decoration::Band(size) if top as f32 + p.y+p.size<=size as f32)
        {
            return None;
        }
    }
    if !matches!(profile.shape, Decoration::Tracked) {
        let id = source.frame.object_id();
        plan.decorations.push(profile.rectangle(id, bounds)?);
        // In style 06 the secondary edge is inset by the 0401 interval.
        // Only draw the inner dots when both strokes fit without touching.
        if let Decoration::Outline { stroke, gap, .. } = profile.shape
            && gap > stroke
            && 2 * gap + stroke < w.min(h)
        {
            let [x, y, w, h] = bounds;
            let mut inner = profile.rectangle(id, [x + gap, y + gap, w - 2 * gap, h - 2 * gap])?;
            inner.radius = (inner.radius - hundredth_millimeters_to_css_px(gap)).max(0.);
            inner.effect = FrameEffect::Dotted;
            plan.decorations.push(inner);
        }
    }
    Some(plan)
}
