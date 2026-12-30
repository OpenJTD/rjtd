//! Static drawing subset of a classless METAFILE snapshot. Use only the
//! observed window setup, alternate-filled polygons and complete ellipses.
//! No OS playback, external resources or execution of escape records.
use crate::*;
use std::{fmt::Write, sync::Arc};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EmbeddedMetafile {
    pub(crate) frame: ObjectEmbeddingFrameCandidate,
    extent: [u16; 2],
    shapes: Arc<[(u32, Shape)]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Shape {
    Ellipse([u16; 4]),
    Polygons(Vec<Vec<[u16; 2]>>),
}

struct Records<'a> {
    rest: &'a [u8],
    maximum: usize,
    largest: usize,
    left: usize,
}

impl<'a> Records<'a> {
    fn next(&mut self) -> Option<(u16, &'a [u8])> {
        self.left = self.left.checked_sub(1)?;
        let words = usize::try_from(read_le32_at(self.rest, 0)?).ok()?;
        if !(3..=self.maximum).contains(&words) {
            return None;
        }
        self.largest = self.largest.max(words);
        let (r, rest) = self.rest.split_at_checked(words.checked_mul(2)?)?;
        self.rest = rest;
        Some((read_le16_at(r, 4)?, &r[6..]))
    }

    fn take(&mut self, kind: u16) -> Option<&'a [u8]> {
        let (k, p) = self.next()?;
        (kind == k).then_some(p)
    }

    // The outer origin and extent are replaced before any drawing.
    fn window(&mut self) -> Option<([u16; 2], bool)> {
        if self.take(0x20b)?.len() != 4 || self.take(0x20c)?.len() != 4 {
            return None;
        }
        let saved = read_le16_at(self.rest, 4)? == 0x1e;
        if saved && !self.take(0x1e)?.is_empty() {
            return None;
        }
        let ext = self.take(0x20c)?;
        if ext.len() != 4 || self.take(0x20b)? != [0; 4] {
            return None;
        }
        let w = read_le16_at(ext, 2)?;
        let h = read_le16_at(ext, 0)?;
        if w == 0 || h == 0 || w > i16::MAX as u16 || h > i16::MAX as u16 {
            return None;
        }
        if saved {
            if self.take(0x102)? != [2, 0]
                || self.take(0x201)? != [255, 255, 255, 0]
                || self.take(0x209)? != [0; 4]
                || self.take(0x12e)? != [24, 0]
            {
                return None;
            }
            let clip = self.take(0x416)?;
            if clip.get(..4)? != ext || clip.get(4..)? != [0; 4] {
                return None;
            }
        } else if self.take(0x105)? != [1, 0]
            || self.take(0x104)? != [13, 0]
            || self.take(0x106)? != [1, 0]
            || self.take(0x102)? != [2, 0]
            || self.take(0x201)? != [255, 255, 255, 0]
            || self.take(0x12e)? != [24, 0]
        {
            return None;
        }
        Some(([w, h], saved))
    }

    fn finish(&mut self, saved: bool) -> Option<()> {
        if saved && self.take(0x127)? != [255; 2] {
            return None;
        }
        // Only a bounded terminal MFCOMMENT is present in this profile.
        // Its payload has no drawing semantics and remains opaque.
        if read_le16_at(self.rest, 4)? == 0x626 {
            let p = self.take(0x626)?;
            let len = usize::from(read_le16_at(p, 2)?);
            if read_le16_at(p, 0)? != 15 || p.len() != 4 + len.next_multiple_of(2) {
                return None;
            }
        }
        (self.take(0)?.is_empty() && self.rest.is_empty() && self.largest == self.maximum)
            .then_some(())
    }
}

#[derive(Clone, Copy)]
enum Object {
    Pen { null: bool },
    Brush(u32),
}

fn drawing(kind: u16, p: &[u8], [w, h]: [u16; 2]) -> Option<Shape> {
    if kind == 0x418 {
        let [b, r, y, x] = [0, 2, 4, 6].map(|i| read_le16_at(p, i));
        let (x, y, r, b) = (x?, y?, r?, b?);
        return (p.len() == 8 && x < r && y < b && r <= w && b <= h)
            .then_some(Shape::Ellipse([x, y, r, b]));
    }
    let (counts, mut points) = match kind {
        0x324 => p.split_at_checked(2)?,
        0x538 => {
            let count = usize::from(read_le16_at(p, 0)?);
            if !(1..=256).contains(&count) {
                return None;
            }
            p.get(2..)?.split_at_checked(2 * count)?
        }
        _ => return None,
    };
    let mut polygons = Vec::new();
    for count in counts.as_chunks::<2>().0 {
        let n = usize::from(u16::from_le_bytes(*count));
        if n < 3 {
            return None;
        }
        let (bytes, rest) = points.split_at_checked(4 * n)?;
        points = rest;
        let mut polygon = Vec::with_capacity(n);
        for &[a, b, c, d] in bytes.as_chunks::<4>().0 {
            let x = u16::from_le_bytes([a, b]);
            let y = u16::from_le_bytes([c, d]);
            if x > w || y > h {
                return None;
            }
            polygon.push([x, y]);
        }
        polygons.push(polygon);
    }
    points.is_empty().then_some(Shape::Polygons(polygons))
}

// WMF allocates the first free object slot. A selected object must
// remain live, and this profile never draws with a visible pen.
fn shapes(r: &mut Records<'_>, extent: [u16; 2], n: usize) -> Option<Vec<(u32, Shape)>> {
    let mut slots = vec![None; n];
    let (mut pen, mut brush) = (None, None);
    let mut out = Vec::new();
    while !matches!(read_le16_at(r.rest, 4)?, 0x127 | 0x626 | 0) {
        let (k, p) = r.next()?;
        match (k, p) {
            (0x2fa, [style @ (0 | 5), 0, 0, 0, 0, 0, 0, 0, 0, 0, 34, 0]) => {
                *slots.iter_mut().find(|s| s.is_none())? = Some(Object::Pen { null: *style == 5 });
            }
            (0x2fc, [0, 0, red, green, blue, 0, 0, 0]) => {
                let rgb = u32::from_be_bytes([0, *red, *green, *blue]);
                *slots.iter_mut().find(|s| s.is_none())? = Some(Object::Brush(rgb));
            }
            (0x12d | 0x1f0, [lo, hi]) => {
                let i = usize::from(u16::from_le_bytes([*lo, *hi]));
                let slot = slots.get_mut(i)?;
                let object = (*slot)?;
                if k == 0x1f0 {
                    if pen == Some(i) || brush == Some(i) {
                        return None;
                    }
                    *slot = None;
                } else {
                    match object {
                        Object::Pen { .. } => pen = Some(i),
                        Object::Brush(_) => brush = Some(i),
                    }
                }
            }
            (0x102, [1, 0]) if out.is_empty() => {}
            (0x324 | 0x538 | 0x418, _) => {
                let Object::Pen { null: true } = slots[pen?]? else {
                    return None;
                };
                let Object::Brush(rgb) = slots[brush?]? else {
                    return None;
                };
                out.push((rgb, drawing(k, p, extent)?));
            }
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

impl EmbeddedMetafile {
    pub(crate) fn parse(frame: ObjectEmbeddingFrameCandidate, b: &[u8]) -> Option<Self> {
        if !b.starts_with(b"METAFILE\0")
            || b.len() > 256 * 1024
            || b.get(28..36)? != [0, 0, 20, 0, 8, 0, 0, 0]
            || b.get(48..54)? != [1, 0, 9, 0, 0, 3]
            || b.get(64..66)? != [0, 0]
            || usize::try_from(read_le32_at(b, 54)?).ok()?.checked_mul(2)? != b.len() - 48
        {
            return None;
        }
        let slots = usize::from(read_le16_at(b, 58)?);
        if !(1..=64).contains(&slots) {
            return None;
        }
        let mut r = Records {
            rest: b.get(66..)?,
            maximum: usize::try_from(read_le32_at(b, 60)?).ok()?,
            largest: 0,
            left: 8192,
        };
        let (extent, saved) = r.window()?;
        let source = extent.map(|v| (u32::from(v) * 2540 + 48) / 96);
        if source != [read_le32_at(b, 36)?, read_le32_at(b, 40)?]
            || source
                != [
                    u32::from(frame.primary_width()),
                    u32::from(frame.primary_height()),
                ]
        {
            return None;
        }
        let shapes = shapes(&mut r, extent, slots)?;
        r.finish(saved)?;
        Some(Self {
            frame,
            extent,
            shapes: shapes.into(),
        })
    }

    pub(crate) fn paths(&self, bbox: [u32; 4], mut push: impl FnMut(usize, u32, &str)) {
        let [x, y, w, h] = bbox.map(hundredth_millimeters_to_css_px);
        let at = |[a, b]: [u16; 2]| {
            (
                x + f32::from(a) * w / f32::from(self.extent[0]),
                y + f32::from(b) * h / f32::from(self.extent[1]),
            )
        };
        for (i, (rgb, shape)) in self.shapes.iter().enumerate() {
            let mut d = String::new();
            match shape {
                Shape::Ellipse([l, t, r, b]) => {
                    let (x, y) = at([*l, *t]);
                    let (u, v) = at([*r, *b]);
                    let (rx, ry, mid) = ((u - x) / 2., (v - y) / 2., (v + y) / 2.);
                    let _ = write!(
                        d,
                        "M {x:.3} {mid:.3} A {rx:.3} {ry:.3} 0 1 0 {u:.3} {mid:.3} A {rx:.3} {ry:.3} 0 1 0 {x:.3} {mid:.3} Z"
                    );
                }
                Shape::Polygons(parts) => {
                    for path in parts {
                        for (j, &point) in path.iter().enumerate() {
                            let (a, b) = at(point);
                            let cmd = if j == 0 { "M" } else { "L" };
                            let _ = write!(d, "{cmd} {a:.3} {b:.3} ");
                        }
                        d.push('Z');
                    }
                }
            }
            push(i, *rgb, &d);
        }
    }
}

#[test]
fn recorded_metafile_requires_complete_bounded_polygons() {
    let mut triangle = [3, 0, 0, 0, 1, 0, 10, 0, 2, 0, 3, 0, 9, 0];
    assert!(drawing(0x324, &triangle, [10, 10]).is_some());
    for n in 0..triangle.len() {
        assert!(drawing(0x324, &triangle[..n], [10, 10]).is_none());
    }
    assert!(drawing(0x324, &triangle, [9, 10]).is_none());
    triangle[0] = 2;
    assert!(drawing(0x324, &triangle, [10, 10]).is_none());
    let mut multi = vec![2, 0, 3, 0, 3, 0];
    multi.extend_from_slice(&triangle[2..]);
    multi.extend_from_slice(&triangle[2..]);
    assert!(drawing(0x538, &multi, [10, 10]).is_some());
    multi[4] = 4;
    assert!(drawing(0x538, &multi, [10, 10]).is_none());
}

#[test]
fn recorded_metafile_does_not_process_unknown_escape_or_invalid_handles() {
    let stream = |rest| Records {
        rest,
        largest: 0,
        maximum: 6,
        left: 4,
    };
    let escape = [6, 0, 0, 0, 0x26, 6, 15, 0, 2, 0, 0, 0, 3, 0, 0, 0, 0, 0];
    assert!(stream(&escape).finish(false).is_some());
    let mut unknown = escape;
    unknown[6] = 1;
    assert!(stream(&unknown).finish(false).is_none());
    assert!(stream(&escape[..16]).finish(false).is_none());
    let invalid = [4, 0, 0, 0, 0x2d, 1, 0, 0, 3, 0, 0, 0, 0, 0];
    assert!(shapes(&mut stream(&invalid), [1, 1], 1).is_none());
    let huge = [255, 255, 255, 255, 0, 0];
    assert!(stream(&huge).next().is_none());
}
