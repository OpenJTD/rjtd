//! A bounded outline with concentric rings, or a filled circular marker.
//! Other compound FDM paint programs keep their original diagnostics.
use super::*;

#[derive(Debug, Clone)]
pub(super) struct Outline {
    pub(super) d: String,
    pub(super) fill: Option<String>,
    pub(super) pen: f32,
    pub(super) stroke: Option<String>,
    pub(super) gradient: Option<Shading>,
}

struct Coordinates {
    x: u32,
    y: u32,
    limits: ObjectFdmIndexBbox,
}

impl Coordinates {
    fn point(&self, x: i32, y: i32) -> Option<(f32, f32)> {
        let b = self.limits;
        if !(b.left()..=b.top()).contains(&x) || !(b.right()..=b.bottom()).contains(&y) {
            return None;
        }
        let at = |base: u32, n: i32| millimeters_to_css_px((base as f32 + n as f32 * 2.5) / 100.);
        Some((
            at(self.x, x.checked_sub(b.left())?),
            at(self.y, y.checked_sub(b.right())?),
        ))
    }

    fn ring(&self, ellipse: ObjectFdmVectorEllipse) -> Option<String> {
        let c = ellipse.center();
        let (rx, ry) = (ellipse.radius_x(), ellipse.radius_y());
        if rx <= 0 || ry <= 0 {
            return None;
        }
        let (left, top) = self.point(c.x().checked_sub(rx)?, c.y().checked_sub(ry)?)?;
        let (right, bottom) = self.point(c.x().checked_add(rx)?, c.y().checked_add(ry)?)?;
        let (x, y) = ((right - left) * 0.5, (bottom - top) * 0.5);
        let mid = (top + bottom) * 0.5;
        Some(format!(
            "M {left:.3} {mid:.3} A {x:.3} {y:.3} 0 1 0 {right:.3} {mid:.3} A {x:.3} {y:.3} 0 1 0 {left:.3} {mid:.3} Z"
        ))
    }

    fn shape(&self, entry: &ObjectFdmIndexEntryCandidate) -> Option<Outline> {
        let [poly, outer, inner] = entry.vector_commands() else {
            return None;
        };
        if entry.vector_len() > usize::from(u16::MAX)
            || entry.vector_prefix().get(..8)?
                != [
                    1,
                    0,
                    11,
                    96,
                    (entry.vector_len() >> 8) as u8,
                    entry.vector_len() as u8,
                    0,
                    3,
                ]
            || poly.marker() != &[255, 0, 6, 96]
            || poly.style_word() != 12
            || !poly.curve_segments().is_empty()
            || poly.fill_color().is_some()
            || poly.stroke_color().is_some()
            || poly.relative_offset() != 58
            || outer.relative_offset() != 58 + poly.record_len()
            || inner.relative_offset() != outer.relative_offset() + 34
            || entry.vector_len() != inner.relative_offset() + 34
        {
            return None;
        }
        let points = poly.path_points();
        if points.len() < 4
            || points.first() != points.last()
            || points.len() * 8 + 18 != poly.record_len()
        {
            return None;
        }
        let b = self.limits;
        if points.iter().map(|p| p.x()).min()? != b.left()
            || points.iter().map(|p| p.x()).max()? != b.top()
            || points.iter().map(|p| p.y()).min()? != b.right()
            || points.iter().map(|p| p.y()).max()? != b.bottom()
        {
            return None;
        }
        let mut d = String::new();
        for (i, p) in points[..points.len() - 1].iter().enumerate() {
            let (x, y) = self.point(p.x(), p.y())?;
            let op = if i == 0 { 'M' } else { 'L' };
            d.push_str(&format!("{op} {x:.3} {y:.3} "));
        }
        d.push('Z');
        let a = outer.ellipse()?;
        let b = inner.ellipse()?;
        if a.center() != b.center() || a.radius_x() <= b.radius_x() || a.radius_y() <= b.radius_y()
        {
            return None;
        }
        for ring in [outer, inner] {
            if ring.marker() != &[255, 0, 4, 96]
                || ring.style_word() != 1
                || ring.record_len() != 34
                || ring.ellipse()?.color() != Some(0)
            {
                return None;
            }
            d.push(' ');
            d.push_str(&self.ring(ring.ellipse()?)?);
        }
        Some(Outline {
            stroke: Some("#000000".into()),
            gradient: None,
            d,
            fill: None,
            pen: 0.16,
        })
    }

    fn marker(
        &self,
        vector: &ObjectStreamCandidate,
        entry: &ObjectFdmIndexEntryCandidate,
    ) -> Option<Outline> {
        let color = entry.marker_fill?;
        let b = self.limits;
        let e = command_at(vector, entry.vector_offset().checked_add(46)?)?.ellipse()?;
        let radius = e.radius_x();
        if radius <= 0 || radius != e.radius_y() {
            return None;
        }
        let c = e.center();
        if c.x().checked_sub(radius + 4)? != b.left()
            || c.x().checked_add(radius + 4)? != b.top()
            || c.y().checked_sub(radius + 4)? != b.right()
            || c.y().checked_add(radius + 4)? != b.bottom()
        {
            return None;
        }
        let [red, green, blue, _] = color.to_le_bytes();
        Some(Outline {
            stroke: Some("#000000".into()),
            gradient: None,
            d: self.ring(e)?,
            fill: Some(format!("#{red:02x}{green:02x}{blue:02x}")),
            pen: hundredth_millimeters_to_css_px(20),
        })
    }
}

// A solid fill with a second, white background color and a full
// ellipse primitive. This profile includes half the pen in each bound.
pub(super) fn ellipse(
    vector: &ObjectStreamCandidate,
    entry: &ObjectFdmIndexEntryCandidate,
    [x, y, w, h]: [u32; 4],
    bytes: &[u8],
) -> Option<Outline> {
    let b = entry.bbox();
    check_extent(b.left(), b.top(), w)?;
    check_extent(b.right(), b.bottom(), h)?;
    if bytes.get(6..20)? != [0, 1, 0, 0, 0, 0, 2, 0, 0, 0, 8, 0, 0, 0]
        || bytes.get(40..56)? != [0, 255, 255, 255, 0, 46, 255, 0, 4, 96, 0, 34, 0, 0, 0, 16]
        || bytes.get(60..62)? != [0, 0]
        || bytes.get(74..)? != [0, 0, 90, 0, 0, 0]
        || [
            read_i32_be_at(bytes, 20)?,
            read_i32_be_at(bytes, 24)?,
            read_i32_be_at(bytes, 28)?,
            read_i32_be_at(bytes, 32)?,
        ] != [b.left(), b.right(), b.top(), b.bottom()]
    {
        return None;
    }
    let e = command_at(vector, entry.vector_offset().checked_add(46)?)?.ellipse()?;
    let c = e.center();
    let rx = e.radius_x().checked_add(8)?;
    let ry = e.radius_y().checked_add(8)?;
    if c.x().checked_sub(rx)? != b.left()
        || c.x().checked_add(rx)? != b.top()
        || c.y().checked_sub(ry)? != b.right()
        || c.y().checked_add(ry)? != b.bottom()
    {
        return None;
    }
    let color = |offset| {
        let [r, g, b, 0] = read_be32_at(bytes, offset)?.to_le_bytes() else {
            return None;
        };
        Some(format!("#{r:02x}{g:02x}{b:02x}"))
    };
    Some(Outline {
        d: Coordinates { x, y, limits: b }.ring(e)?,
        fill: Some(color(36)?),
        stroke: Some(color(56)?),
        pen: hundredth_millimeters_to_css_px(40),
        gradient: None,
    })
}

pub(super) fn project(
    vector: &ObjectStreamCandidate,
    entry: &ObjectFdmIndexEntryCandidate,
    [x, y, _, _]: [u32; 4],
) -> Option<Outline> {
    let coordinates = Coordinates {
        x,
        y,
        limits: entry.bbox(),
    };
    match entry.kind() {
        0xb00 => coordinates.shape(entry),
        0xa00 => coordinates.marker(vector, entry),
        _ => None,
    }
}
