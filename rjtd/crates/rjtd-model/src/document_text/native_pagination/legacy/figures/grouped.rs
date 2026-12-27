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
        || read_be16_at(bytes, 0)? != 0x100
        || read_be16_at(bytes, 2)? != e.kind() | 0x60
        || usize::from(read_be16_at(bytes, 4)?) != bytes.len()
    {
        return None;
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
