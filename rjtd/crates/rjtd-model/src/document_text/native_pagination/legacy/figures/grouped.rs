//! Frame-relative lines and paths in page-grouped vector indexes. Reuse
//! model command points, checking the paint header and compound offsets
//! against the matching segment. Complex paint remains diagnostic.
use super::*;

struct Placement {
    frame: [u32; 4],
    bounds: ObjectFdmIndexBbox,
}

fn axis(origin: u32, delta: i32, size: u32, limit: f32, lo: i32, hi: i32) -> Option<u32> {
    let start = origin.checked_add_signed(delta)?;
    let span = u32::try_from(hi.checked_sub(lo)?).ok()?;
    // Editable frame dimensions can differ from pen-inclusive bounds by
    // about one stroke. Require agreement to 0.30 mm on both axes.
    if span == 0
        || span.checked_mul(5)?.abs_diff(size.checked_mul(2)?) > 60
        || hundredth_millimeters_to_css_px(start.checked_add(size)?) > limit
    {
        return None;
    }
    Some(start)
}

impl Placement {
    fn read(
        sheet: &Sheet,
        f: &ObjectFrameRecordCandidate,
        a: &FrameAnchor,
        b: ObjectFdmIndexBbox,
    ) -> Option<Self> {
        let raw = frame_record(f)?.raw_bytes();
        if sheet.columns != 1
            || a.parent.is_some()
            || raw.get(16..26)? != [0, 1, 0, 1, 0, 0, 0, 0, 0, 0]
            || !matches!(read_be16_at(raw, 46)?, 1 | 4)
            || raw.get(48..)?.iter().any(|b| *b != 0)
        {
            return None;
        }
        let (w, h) = (u32::from(f.width()), u32::from(f.height()));
        let x = axis(
            a.x,
            read_i32_be_at(raw, 26)?,
            w,
            sheet.layout.width_px(),
            b.left(),
            b.top(),
        )?;
        let y = axis(
            a.y,
            read_i32_be_at(raw, 30)?,
            h,
            sheet.layout.height_px(),
            b.right(),
            b.bottom(),
        )?;
        Some(Self {
            frame: [x, y, w, h],
            bounds: b,
        })
    }

    fn point(&self, p: ObjectFdmVectorPoint) -> Option<[f32; 2]> {
        let b = self.bounds;
        let [x, y, w, h] = self.frame;
        if !(b.left()..=b.top()).contains(&p.x()) || !(b.right()..=b.bottom()).contains(&p.y()) {
            return None;
        }
        let at = |origin: u32, extent: u32, v: i32, lo: i32, hi: i32| {
            millimeters_to_css_px(
                (origin as f32 + extent as f32 * (v - lo) as f32 / (hi - lo) as f32) / 100.,
            )
        };
        Some([
            at(x, w, p.x(), b.left(), b.top()),
            at(y, h, p.y(), b.right(), b.bottom()),
        ])
    }

    fn path(&self, c: &ObjectFdmVectorCommandCandidate, pen: f32, filled: bool) -> Option<Shape> {
        let (first, rest) = c.path_points().split_first()?;
        let [x, y] = self.point(*first)?;
        let mut d = format!("M {x:.3} {y:.3}");
        let curves = c.curve_segments();
        if !curves.is_empty() && curves.len() != rest.len() {
            return None;
        }
        for (i, &p) in rest.iter().enumerate() {
            let [x, y] = self.point(p)?;
            if let Some(curve) = curves.get(i) {
                let [a, b] = self.point(curve.control_1())?;
                let [u, v] = self.point(curve.control_2())?;
                d.push_str(&format!(" C {a:.3} {b:.3} {u:.3} {v:.3} {x:.3} {y:.3}"));
            } else {
                d.push_str(&format!(" L {x:.3} {y:.3}"));
            }
        }
        if rest.last() == Some(first) {
            d.push_str(" Z");
        } else if filled {
            return None;
        }
        Some(Shape::Outline(outline::Outline {
            d,
            stroke: Some("#000000".into()),
            gradient: None,
            pen,
            fill: filled.then(|| "#000000".into()),
        }))
    }
}

struct Segment<'a> {
    bytes: &'a [u8],
    vector: &'a ObjectStreamCandidate,
    start: usize,
    placement: Placement,
}

impl Segment<'_> {
    fn primitive(
        &self,
        offset: usize,
        kind: u8,
        style: u16,
        units: u16,
        count: usize,
    ) -> Option<Shape> {
        let c = command_at(self.vector, self.start.checked_add(offset)?)?;
        let len = match kind {
            1 => 32,
            6 => 18 + count * 8,
            9 => 18 + count * 8 + (count - 1) * 16 + count.next_multiple_of(2),
            _ => return None,
        };
        let record = self.bytes.get(offset..offset.checked_add(len)?)?;
        if record[..4] != [if offset == 0 { 1 } else { 255 }, 0, kind, 96]
            || read_be16_at(record, 6)? != style
            || read_be16_at(record, 8)? != units
            || record[10..16] != [0; 6]
            || c.record_len() != len
            || usize::from(c.declared_record_len()) != len
            || c.path_points().len() != count
            || (kind == 9 && c.curve_segments().len() + 1 != count)
        {
            return None;
        }
        let pen = millimeters_to_css_px(f32::from(units) / 40.);
        if kind == 1 {
            let [a, b] = c.path_points() else {
                return None;
            };
            if offset == 0 {
                let bounds = self.placement.bounds;
                let r = i32::from(units.div_ceil(2));
                if a.x().min(b.x()).checked_sub(r)? != bounds.left()
                    || a.x().max(b.x()).checked_add(r)? != bounds.top()
                    || a.y().min(b.y()).checked_sub(r)? != bounds.right()
                    || a.y().max(b.y()).checked_add(r)? != bounds.bottom()
                {
                    return None;
                }
            }
            let [x1, y1] = self.placement.point(*a)?;
            let [x2, y2] = self.placement.point(*b)?;
            return Some(Shape::Line([x1, y1, x2, y2], pen));
        }
        self.placement
            .path(c, pen, kind == 6 && style == 8 && units == 1)
    }

    // Walk direct children in stored order. A paint wrapper owns exactly
    // one polygon. Its fill is BGR, while the child pen is stored as RGB.
    fn painted_paths(&self, commands: &[ObjectFdmVectorCommandCandidate]) -> Option<Vec<Shape>> {
        let count = usize::from(read_be16_at(self.bytes, 6)?);
        let mut offset = 52 + 2 * count;
        let mut iter = commands.iter();
        let mut shapes = Vec::new();
        let mut has_fill = false;
        for i in 0..count {
            if usize::from(read_be16_at(self.bytes, 52 + 2 * i)?) != offset {
                return None;
            }
            let parent = iter.next()?;
            if parent.relative_offset() != offset {
                return None;
            }
            let end = offset.checked_add(parent.record_len())?;
            let record = self.bytes.get(offset..end)?;
            if usize::from(read_be16_at(record, 4)?) != record.len() {
                return None;
            }
            let mut gradient_end = None;
            let (path, fill) = if parent.marker() == &[255, 0, 10, 96] {
                let child = usize::from(read_be16_at(record, 44)?);
                if !matches!(child, 46 | 48) || read_be16_at(record, 6)? != 1 {
                    return None;
                }
                let c = iter.next()?;
                let child_end = child.checked_add(c.record_len())?;
                if child == 48 {
                    // The second offset points to a 32-byte shading record.
                    if record.get(16..20)? != [12, 0, 34, 0] {
                        return None;
                    }
                    if read_be16_at(record, 46)? as usize != child_end
                        || child_end + 32 != record.len()
                        || record.get(child_end..child_end + 4)? != [0, 1, 0, 32]
                    {
                        return None;
                    }
                    gradient_end = Some(fdm_vector_css_color(read_be32_at(record, 40)?)?);
                } else if child_end != record.len() {
                    return None;
                }
                if c.relative_offset() != offset + child || c.marker() != &[255, 0, 6, 96] {
                    return None;
                }
                (c, Some(fdm_vector_css_color(read_be32_at(record, 36)?)?))
            } else {
                (parent, None)
            };
            let bytes = self.bytes.get(
                path.relative_offset()..path.relative_offset().checked_add(path.record_len())?,
            )?;
            let points = path.path_points().len();
            let units = read_be16_at(bytes, 8)?;
            let rgb = read_be32_at(bytes, 12)?;
            if !(1..=32).contains(&units)
                || rgb > 0xffffff
                || read_be16_at(bytes, 10)? != 0
                || usize::from(read_be16_at(bytes, 4)?) != bytes.len()
            {
                return None;
            }
            let len = match (path.marker(), path.style_word()) {
                ([255, 0, 1, 96], 0) if points == 2 => 32,
                ([255, 0, 6, 96], 0 | 8 | 128) if points >= 2 => {
                    18 + 8 * points
                        + if path.style_word() == 128 {
                            points.next_multiple_of(2)
                        } else {
                            0
                        }
                }
                _ => return None,
            };
            if bytes.len() != len {
                return None;
            }
            let pen = millimeters_to_css_px(f32::from(units) / 40.);
            let Shape::Outline(mut mark) = self.placement.path(path, pen, false)? else {
                return None;
            };
            has_fill |= fill.is_some();
            mark.fill = fill;
            mark.gradient = gradient_end.map(Shading::Vertical);
            mark.stroke = Some(format!("#{rgb:06x}"));
            shapes.push(Shape::Outline(mark));
            offset = end;
        }
        (has_fill && offset == self.bytes.len() && iter.next().is_none()).then_some(shapes)
    }

    fn compound(&self, kind: u16, offsets: &[u16]) -> Option<()> {
        let b = self.placement.bounds;
        let p = self.bytes;
        if read_be16_at(p, 6)? as usize != offsets.len()
            || [
                read_i32_be_at(p, 20)?,
                read_i32_be_at(p, 24)?,
                read_i32_be_at(p, 28)?,
                read_i32_be_at(p, 32)?,
            ] != [b.left(), b.right(), b.top(), b.bottom()]
        {
            return None;
        }
        let start = if kind == 0xa00 { 44 } else { 52 };
        for (i, &off) in offsets.iter().enumerate() {
            if read_be16_at(p, start + i * 2)? != off {
                return None;
            }
        }
        Some(())
    }
}

pub(super) fn project(
    doc: &Document,
    sheet: &Sheet,
    f: &ObjectFrameRecordCandidate,
    a: &FrameAnchor,
    vector: &ObjectStreamCandidate,
    e: &ObjectFdmIndexEntryCandidate,
) -> Option<Vec<Shape>> {
    let placement = Placement::read(sheet, f, a, e.bbox())?;
    let mut streams = doc
        .raw_streams()
        .iter()
        .filter(|s| s.name() == vector.path());
    let start = e.vector_offset();
    let bytes = streams.next()?.bytes().get(start..e.next_vector_offset())?;
    if streams.next().is_some()
        || !bytes.starts_with(e.vector_prefix())
        || read_be16_at(bytes, 0)? != if sheet.middle.is_some() { 0x140 } else { 0x100 }
        || read_be16_at(bytes, 2)? != e.kind() | 0x60
        || usize::from(read_be16_at(bytes, 4)?) != bytes.len()
    {
        return None;
    }
    if let Some(mid) = sheet.middle {
        // The saved FDM origin is local to the face's text area. Check
        // both axes against the independent line anchor and frame offset.
        let [x, y, ..] = placement.frame;
        let top = if a.y >= mid {
            mid + sheet.gap / 2
        } else {
            sheet.top
        };
        let local = |v: i32| u32::try_from(v.checked_add(0x4000)?).ok()?.checked_mul(5);
        let b = placement.bounds;
        if e.kind() != 0xa00
            || bytes.len() != 80
            || local(b.left())?.abs_diff(x.checked_sub(sheet.left)?.checked_mul(2)?) > 1
            || local(b.right())?.abs_diff(y.checked_sub(top)?.checked_mul(2)?) > 1
        {
            return None;
        }
        let mark = outline::ellipse(vector, e, placement.frame, bytes)?;
        return Some(vec![Shape::Outline(mark)]);
    }
    let s = Segment {
        bytes,
        vector,
        start,
        placement,
    };
    let style = read_be16_at(bytes, 6)?;
    let pen = read_be16_at(bytes, 8)?;
    let paths = match (e.kind(), bytes.len(), style, pen) {
        (0x100, 32, 0, 8 | 21 | 32) => vec![s.primitive(0, 1, 0, pen, 2)?],
        (0x600, 58, 0x108, 8) => vec![s.primitive(0, 6, style, 8, 5)?],
        (0x600, 378, 0x108 | 0x208, 8) => vec![s.primitive(0, 6, style, 8, 45)?],
        (0xa00, 488, 1, 0) => {
            s.compound(e.kind(), &[46])?;
            vec![s.primitive(46, 6, 9, 8, 53)?]
        }
        (0xb00, 130, 2, 0x300) => {
            s.compound(e.kind(), &[56, 88])?;
            vec![s.primitive(56, 1, 0, 32, 2)?, s.primitive(88, 6, 0, 32, 3)?]
        }
        (0xb00, _, 3..=256, 0) => {
            let header = fdm_vector_segment_header(bytes)?;
            s.compound(e.kind(), &header.command_offsets)?;
            s.painted_paths(e.vector_commands())?
        }
        (0xb00, 184, 2, 0) => {
            s.compound(e.kind(), &[56, 88])?;
            if bytes[88..96] != [255, 0, 10, 96, 0, 96, 0, 1] || read_be16_at(bytes, 132)? != 46 {
                return None;
            }
            vec![s.primitive(56, 1, 0, 21, 2)?, s.primitive(134, 6, 8, 1, 4)?]
        }
        (0xb00, 444, 2, 0) => {
            s.compound(e.kind(), &[56, 250])?;
            vec![
                s.primitive(56, 6, 0, 8, 22)?,
                s.primitive(250, 6, 0, 8, 22)?,
            ]
        }
        (0xb00, 312, 2, 0x1400) if bytes[260..264] == [0, 5, 0, 52] => {
            s.compound(e.kind(), &[56, 158])?;
            vec![
                s.primitive(56, 9, 0x80, 10, 4)?,
                s.primitive(158, 9, 0x80, 10, 4)?,
            ]
        }
        (0xb00, 334, 1, 0x1400) if bytes[282..286] == [0, 5, 0, 52] => {
            s.compound(e.kind(), &[54])?;
            vec![s.primitive(54, 9, 0x2c0, 10, 9)?]
        }
        _ => return None,
    };
    Some(paths)
}

#[test]
fn recorded_grouped_frame_checks_signed_origin_paper_and_bounds() {
    assert_eq!(axis(2000, -12, 40, 800., -12834, -12826), Some(1988));
    assert!(axis(0, -12, 40, 800., -12834, -12826).is_none());
    assert!(axis(2000, -12, 40, 70., -12834, -12826).is_none());
    assert!(axis(2000, 0, 1000, 800., -12834, -12826).is_none());
    assert!(axis(2000, 0, 20, 800., i32::MIN, i32::MAX).is_none());
}
