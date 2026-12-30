//! Figure slots follow the type-4 subsequence of Frame, independent of
//! object ID. Validate both coordinate systems and the separate fill
//! directory before admitting any of the grouped figures.
use super::*;
use crate::document_text_text_style::document_view_style_payload;

mod recorded;
pub(crate) use recorded::{RecordedGradient, recorded_paths};

struct Map {
    bounds: ObjectFdmIndexBbox,
    origin: [i32; 2],
}

impl Map {
    fn point(&self, x: i32, y: i32, control: bool) -> Option<[f64; 2]> {
        let b = self.bounds;
        let axis = |v: i32, lo: i32, hi: i32, at: i32| {
            // Tangents can leave the extrema of a cubic. End points
            // themselves must stay within the indexed frame.
            let extra = if control { hi.checked_sub(lo)? } else { 0 };
            if !(lo.checked_sub(extra)?..=hi.checked_add(extra)?).contains(&v) {
                return None;
            }
            Some((f64::from(at) + f64::from(v.checked_sub(lo)?) * 2.5) * 96. / 2540.)
        };
        Some([
            axis(x, b.left(), b.top(), self.origin[0])?,
            axis(y, b.right(), b.bottom(), self.origin[1])?,
        ])
    }

    fn ellipse(&self, e: ObjectFdmVectorEllipse) -> Option<String> {
        let c = e.center();
        let (rx, ry) = (e.radius_x(), e.radius_y());
        let [left, top] = self.point(c.x().checked_sub(rx)?, c.y().checked_sub(ry)?, false)?;
        let [right, bottom] = self.point(c.x().checked_add(rx)?, c.y().checked_add(ry)?, false)?;
        let (u, v, mid) = (
            (right - left) / 2.,
            (bottom - top) / 2.,
            (top + bottom) / 2.,
        );
        Some(format!(
            "M {left:.3} {mid:.3} A {u:.3} {v:.3} 0 1 0 {right:.3} {mid:.3} A {u:.3} {v:.3} 0 1 0 {left:.3} {mid:.3} Z"
        ))
    }

    // A full turn is 0x5a00. The final word rotates the ellipse around
    // its centre. Restrict tilted projections to a complete ellipse
    // whose enclosing circle also fits inside this figure.
    fn tilted_ellipse(&self, e: ObjectFdmVectorEllipse, angle: u16) -> Option<String> {
        let c = e.center();
        let r = e.radius_x().max(e.radius_y());
        self.point(c.x().checked_sub(r)?, c.y().checked_sub(r)?, false)?;
        self.point(c.x().checked_add(r)?, c.y().checked_add(r)?, false)?;
        let [x, y] = self.point(c.x(), c.y(), false)?;
        let rx = f64::from(e.radius_x()) * 96. / 1016.;
        let ry = f64::from(e.radius_y()) * 96. / 1016.;
        let degrees = -f64::from(angle) / 64.;
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (x0, y0, x1, y1) = (x - rx * cos, y - rx * sin, x + rx * cos, y + rx * sin);
        Some(format!(
            "M {x0:.3} {y0:.3} A {rx:.3} {ry:.3} {degrees:.3} 1 0 {x1:.3} {y1:.3} A {rx:.3} {ry:.3} {degrees:.3} 1 0 {x0:.3} {y0:.3} Z"
        ))
    }

    fn primitive(&self, p: &[u8], fill: Option<u32>, budget: &mut usize) -> Option<Path> {
        let marker: [u8; 4] = p.get(..4)?.try_into().ok()?;
        let [255, 0, kind, 0x60] = marker else {
            return None;
        };
        let style = read_be16_at(p, 6)?;
        let units = read_be16_at(p, 8)?;
        if !matches!(units, 8 | 32 | 40)
            || read_be16_at(p, 14)? != 0
            || !matches!(style >> 8, 0 | 0x80 | 0xfe)
            || (style >> 8 == 0xfe && kind != 4)
        {
            return None;
        }
        let stroke = if style & 0x8000 != 0 {
            fill?;
            None
        } else {
            Some((color(p, 10)?, millimeters_to_css_px(f32::from(units) / 40.)))
        };
        let d = self.geometry(p, marker, budget, false)?;
        Some(Path { d, fill, stroke })
    }

    fn geometry(
        &self,
        p: &[u8],
        marker: [u8; 4],
        budget: &mut usize,
        recorded: bool,
    ) -> Option<String> {
        let kind = marker[2];
        let d = if kind == 4 {
            if !matches!(p.len(), 34 | 40) || p.get(28..32)? != [0, 0, 0x5a, 0] {
                return None;
            }
            *budget = budget.checked_sub(4)?;
            let ellipse = fdm_vector_command_ellipse(p, marker)?;
            match read_be16_at(p, 32)? {
                0 => self.ellipse(ellipse)?,
                angle @ 1..0x5a00 if recorded && p.len() == 34 => {
                    self.tilted_ellipse(ellipse, angle)?
                }
                _ => return None,
            }
        } else {
            let points = fdm_vector_command_path_points(p, marker);
            let curves = fdm_vector_command_curve_segments(p, marker, &points);
            let n = points.len();
            let (first, rest) = points.split_first()?;
            if rest.is_empty() {
                return None;
            }
            let end = match kind {
                1 if n == 2 => 32,
                6 => 18 + 8 * n,
                9 if curves.len() == n - 1 => 18 + 8 * n + 16 * (n - 1),
                _ => return None,
            };
            let tail = p.get(end..)?;
            if recorded && !tail.is_empty() {
                if !matches!(kind, 6 | 9)
                    || tail.len() != n.next_multiple_of(2)
                    || (n % 2 == 1 && tail.get(n) != Some(&0))
                    || !tail[..n]
                        .iter()
                        .all(|b| matches!(b, 0 | 1 | 2 | 0x30 | 0x31 | 0x62))
                {
                    return None;
                }
            } else if !tail.is_empty() {
                let flags = tail.get(..n)?;
                if kind == 1
                    || !flags.iter().all(|b| matches!(b, 1 | 0x30 | 0x31))
                    || (n % 2 == 1 && tail.get(n) != Some(&0))
                    || !matches!(tail.get(n.next_multiple_of(2)..)?, [] | [0, 1, 0, 0, 0, 0])
                {
                    return None;
                }
            }
            *budget = budget.checked_sub(n + 2 * curves.len())?;
            let pos = |p: ObjectFdmVectorPoint, c| self.point(p.x(), p.y(), c);
            let [x, y] = pos(*first, false)?;
            let mut d = format!("M {x:.3} {y:.3}");
            for (i, point) in rest.iter().enumerate() {
                let [x, y] = pos(*point, false)?;
                if let Some(curve) = curves.get(i) {
                    let [a, b] = pos(curve.control_1(), true)?;
                    let [u, v] = pos(curve.control_2(), true)?;
                    write!(d, " C {a:.3} {b:.3} {u:.3} {v:.3} {x:.3} {y:.3}").ok()?;
                } else {
                    write!(d, " L {x:.3} {y:.3}").ok()?;
                }
            }
            if points.last() == Some(first) {
                d.push_str(" Z");
            }
            d
        };
        Some(d)
    }
}

fn color(p: &[u8], at: usize) -> Option<u32> {
    let [0, b, g, r] = p.get(at..at + 4)? else {
        return None;
    };
    Some(u32::from_be_bytes([0, *r, *g, *b]))
}

// Counted child offsets must partition the entire group, not just lead to
// plausible commands. An extended ellipse has a separate effect descriptor.
fn children(bytes: &[u8], offset: usize, extra: usize) -> Option<Vec<&[u8]>> {
    let n = usize::from(read_be16_at(bytes, 6)?);
    if !(1..=256).contains(&n) {
        return None;
    }
    let mut cursor = offset + 2 * n + extra;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if usize::from(read_be16_at(bytes, offset + 2 * i)?) != cursor {
            return None;
        }
        let end = cursor + usize::from(read_be16_at(bytes, cursor + 4)?);
        if end < cursor + 16 {
            return None;
        }
        out.push(bytes.get(cursor..end)?);
        cursor = end;
    }
    (cursor == bytes.len()).then_some(out)
}

fn fill_group(map: &Map, p: &[u8], budget: &mut usize, out: &mut Vec<Path>) -> Option<()> {
    let fill = color(p, 36)?;
    let parts = match p.get(16..20)? {
        [8 | 9, 0, 0, 0] if p[8..16] == [0; 8] => children(p, 44, 0)?,
        [12, 0, 40, 0]
            if p.len() == 120
                && read_be16_at(p, 6)? == 1
                && read_be16_at(p, 46)? == 88
                && p[88..92] == [0, 1, 0, 32]
                && p.get(48..52)? == [255, 0, 4, 96] =>
        {
            // Only the underlying solid color and ellipse are projected.
            children(&p[..88], 44, 2)?
        }
        _ => return None,
    };
    for part in parts {
        out.push(map.primitive(part, Some(fill), budget)?);
    }
    Some(())
}

fn origin(start: u32, delta: i32, extent: u16, limit: u32, lo: i32, hi: i32) -> Option<i32> {
    let span = u32::try_from(hi.checked_sub(lo)?).ok()?;
    let at = i32::try_from(start).ok()?.checked_add(delta)?;
    // One FDM unit is 2.5 hundredths of a millimetre. The frame rounds
    // that value. Decorations may extend slightly into the page bleed.
    if span == 0
        || span.checked_mul(5)?.abs_diff(u32::from(extent) * 2) > 1
        || at < -100
        || at.checked_add(i32::from(extent))? > i32::try_from(limit).ok()? + 100
    {
        return None;
    }
    Some(at)
}

pub(super) fn project(
    doc: &Document,
    frames: &[(&ObjectFrameRecordCandidate, u32)],
    budget: &mut usize,
) -> Option<Vec<Drawing>> {
    let (width, height) = doc.page_size_mm100_candidate()?;
    let view = document_view_style_payload(doc, 0x1002)?;
    if view.len() != 34 || view[..2] != [0, 0xf8] || view[12] != 0x40 {
        return None;
    }
    let [left, _, top, _] = page_margins_mm100_at(view, 2)?;
    let figure = raw(doc, "/Figure")?;
    let data = raw(doc, "/FigureData/main_data/FDMVector")?;
    let alpha = raw(doc, "/FigureData/main_data/AlphaBlend")?;
    let mut vectors = doc
        .object_stream_candidates()
        .iter()
        .filter(|s| s.path() == "/FigureData/main_data/FDMVector");
    let entries = vectors.next()?.fdm_index_entry_candidates();
    if vectors.next().is_some()
        || entries.len() != frames.len()
        || figure.len() != 8 + 16 * entries.len()
        || figure[..8] != [0, 1, 0, 4, 0, 2, 0, 1]
        || data.len() > 2 * 1024 * 1024
        || entries.first()?.vector_offset() != 0
        || entries.last()?.next_vector_offset() != data.len()
        || read_be32_at(alpha, 0)? as usize != alpha.len()
        || read_be32_at(alpha, 4)? != 1
        || read_be32_at(alpha, 12)? != 0
        || !(alpha.len() - 16).is_multiple_of(24)
        || read_be32_at(alpha, 8)? as usize != (alpha.len() - 16) / 24
    {
        return None;
    }
    let mut fills = alpha[16..].as_chunks::<24>().0.iter();
    let mut drawings = Vec::new();
    let mut cursor = 0;
    for (i, (&(f, y), entry)) in frames.iter().zip(entries).enumerate() {
        let r = f.raw_bytes();
        let row = &figure[8 + 16 * i..24 + 16 * i];
        let flag = read_be16_at(r, 14)?;
        let p = data.get(entry.vector_offset()..entry.next_vector_offset())?;
        let b = entry.bbox();
        if flag > 1
            || row[..12] != [6, 1, 0, 12, 0, 0, 0, 0, 0, 0, 0, 1]
            || usize::from(read_be16_at(row, 12)?) != i
            || read_be16_at(row, 14)? != 0x100 + flag
            || r[16..26] != [0, 1, 0, 1, 0, 0, 0, 0, 0, 0]
            || cursor != entry.vector_offset()
            || usize::from(read_be16_at(p, 4)?) != p.len()
            || read_be16_at(p, 0)? != 0x100 + 64 * flag
            || read_be16_at(p, 2)? != entry.kind() | 0x60
            || [
                read_i32_be_at(p, 20)?,
                read_i32_be_at(p, 24)?,
                read_i32_be_at(p, 28)?,
                read_i32_be_at(p, 32)?,
            ] != [b.left(), b.right(), b.top(), b.bottom()]
        {
            return None;
        }
        cursor = entry.next_vector_offset();
        let map = Map {
            bounds: b,
            origin: [
                origin(
                    u32::from(left),
                    read_i32_be_at(r, 26)?,
                    f.width(),
                    width,
                    b.left(),
                    b.top(),
                )?,
                origin(
                    u32::from(top) + y,
                    read_i32_be_at(r, 30)?,
                    f.height(),
                    height,
                    b.right(),
                    b.bottom(),
                )?,
            ],
        };
        let mut paths = Vec::new();
        let mut check_fill = |part: u32| {
            let next = fills.next()?;
            (read_be32_at(next, 0)? == 1
                && read_be32_at(next, 4)? as usize == i
                && read_be32_at(next, 8)? == part
                && next[12..] == [0; 12])
                .then_some(())
        };
        match entry.kind() {
            0x0a00 => {
                check_fill(u32::MAX)?;
                fill_group(&map, p, budget, &mut paths)?;
            }
            0x0b00 if p[8..20] == [0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0] => {
                for (j, part) in children(p, 52, 0)?.into_iter().enumerate() {
                    if part.starts_with(&[255, 0, 10, 96]) {
                        check_fill(j as u32)?;
                        fill_group(&map, part, budget, &mut paths)?;
                    } else {
                        paths.push(map.primitive(part, None, budget)?);
                    }
                }
            }
            _ => return None,
        }
        drawings.push(Drawing {
            frame: f.object_id(),
            order: f.object_type(),
            source: "FDMVector",
            index: i,
            paths,
        });
    }
    fills.next().is_none().then_some(drawings)
}
