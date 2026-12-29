//! The ordinary EMF rendition inside JSGrcTxtAlphaImage. Keep the EMF+
//! comments opaque. The validated fallback uses one solid brush at a
//! time, winding fills, and a reversible 1/16 scale in a saved DC.
use super::*;
use std::fmt::Write;

struct Records<'a> {
    rest: &'a [u8],
    remaining: u32,
}

impl<'a> Records<'a> {
    fn next(&mut self) -> Option<(u32, &'a [u8])> {
        loop {
            self.remaining = self.remaining.checked_sub(1)?;
            let kind = read_le32_at(self.rest, 0)?;
            let n = read_le32_at(self.rest, 4)? as usize;
            if n < 8 || !n.is_multiple_of(4) {
                return None;
            }
            let (r, rest) = self.rest.split_at_checked(n)?;
            self.rest = rest;
            if kind != 70 {
                return Some((kind, r));
            }
            if r.get(12..16)? != b"EMF+" || read_le32_at(r, 8)? as usize != n - 12 {
                return None;
            }
        }
    }

    fn take(&mut self, kind: u32, size: usize) -> Option<&'a [u8]> {
        let (t, r) = self.next()?;
        (t == kind && r.len() == size).then_some(r)
    }

    fn value(&mut self, kind: u32, value: u32) -> Option<()> {
        (read_le32_at(self.take(kind, 12)?, 8)? == value).then_some(())
    }
}

fn scale(r: &[u8], factor: f32) -> Option<()> {
    // MWT_LEFTMULTIPLY, no rotation, translation or shear.
    (r.len() == 36
        && read_le32_at(r, 32)? == 2
        && r[8..32]
            .as_chunks::<4>()
            .0
            .iter()
            .zip([factor, 0., 0., factor, 0., 0.])
            .all(|(&v, expected)| v == expected.to_le_bytes()))
    .then_some(())
}

struct Map {
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
    width: f64,
    height: f64,
}

impl Map {
    fn read(d: &[u8], frame: &ObjectFrameRecordCandidate) -> Option<Self> {
        if read_le32_at(d, 0)? != 1
            || read_le32_at(d, 4)? != 108
            || d.get(24..32)? != [0; 8]
            || read_le32_at(d, 32)? != u32::from(frame.width())
            || read_le32_at(d, 36)? != u32::from(frame.height())
            || d.get(40..44)? != b" EMF"
            || read_le32_at(d, 44)? != 0x10000
            || read_le32_at(d, 48)? as usize != d.len()
            || read_le32_at(d, 56)? != 2
            || d.get(60..72)? != [0; 12]
            || d.get(88..100)? != [0; 12]
        {
            return None;
        }
        // Each of the device, millimetre and micrometre fields is an
        // (x, y) pair. Use the finer unit and check the device bounds.
        let step = |axis: usize, extent: u16| {
            let pixels = read_le32_at(d, 72 + axis)?;
            let mm = read_le32_at(d, 80 + axis)?;
            let um = read_le32_at(d, 100 + axis)?;
            if pixels == 0 || mm == 0 || um == 0 || um.abs_diff(mm.checked_mul(1000)?) > 1000 {
                return None;
            }
            let pixel = f64::from(um) / (10. * f64::from(pixels));
            let first = read_le32_at(d, 8 + axis)? as i32;
            let last = read_le32_at(d, 16 + axis)? as i32;
            if first < -1
                || first >= last
                || pixel > f64::from(extent)
                || f64::from(last) * pixel > f64::from(extent) + pixel
            {
                return None;
            }
            Some(pixel / 16.)
        };
        Some(Self {
            x: f64::from(frame.x()),
            y: f64::from(frame.y()),
            dx: step(0, frame.width())?,
            dy: step(4, frame.height())?,
            width: f64::from(frame.width()),
            height: f64::from(frame.height()),
        })
    }

    fn point(&self, out: &mut String, x: i32, y: i32, budget: &mut usize) -> Option<()> {
        *budget = budget.checked_sub(1)?;
        let (x, y) = (f64::from(x) * self.dx, f64::from(y) * self.dy);
        // Bounds may extend a device pixel past the nominal frame.
        if !(-16. * self.dx..=self.width + 16. * self.dx).contains(&x)
            || !(-16. * self.dy..=self.height + 16. * self.dy).contains(&y)
        {
            return None;
        }
        write!(
            out,
            " {:.3} {:.3}",
            (self.x + x) * 96. / 2540.,
            (self.y + y) * 96. / 2540.
        )
        .ok()
    }

    fn path(&self, records: &mut Records<'_>, budget: &mut usize) -> Option<String> {
        let mut d = String::new();
        let mut open = false;
        let mut edges = false;
        loop {
            let (kind, r) = records.next()?;
            match kind {
                27 | 54 if r.len() == 16 && (kind == 54) == open => {
                    d.push(if open { 'L' } else { 'M' });
                    self.point(
                        &mut d,
                        read_le32_at(r, 8)? as i32,
                        read_le32_at(r, 12)? as i32,
                        budget,
                    )?;
                    edges = open;
                    open = true;
                }
                88 | 89 if open => {
                    let points = r.get(28..)?;
                    let n = read_le32_at(r, 24)? as usize;
                    if n == 0 || points.len() / 4 != n || (kind == 88 && !n.is_multiple_of(3)) {
                        return None;
                    }
                    for (j, p) in points.as_chunks::<4>().0.iter().enumerate() {
                        if kind == 89 {
                            d.push('L');
                        } else if j % 3 == 0 {
                            d.push('C');
                        }
                        self.point(
                            &mut d,
                            i32::from(read_le16_at(p, 0)? as i16),
                            i32::from(read_le16_at(p, 2)? as i16),
                            budget,
                        )?;
                    }
                    edges = true;
                }
                61 if open && edges && r.len() == 8 => {
                    d.push('Z');
                    open = false;
                }
                60 if !open && !d.is_empty() && r.len() == 8 => return Some(d),
                _ => return None,
            }
        }
    }
}

pub(super) fn paths(
    bytes: &[u8],
    frame: &ObjectFrameRecordCandidate,
    budget: &mut usize,
) -> Option<Vec<Path>> {
    if !bytes.starts_with(b"JSGrcTxtAlphaImage\0") {
        return None;
    }
    let d = bytes.get(32..)?;
    let map = Map::read(d, frame)?;
    let mut records = Records {
        rest: d.get(108..)?,
        remaining: read_le32_at(d, 52)?.checked_sub(1)?,
    };
    records.take(33, 8)?; // SaveDC
    records.value(98, 1)?; // ICM_OFF
    let mut brush = None;
    let mut paths = Vec::new();
    loop {
        let (kind, r) = records.next()?;
        match kind {
            40 if r.len() == 12 && read_le32_at(r, 8)? == 1 => {
                brush.take()?;
            }
            36 if paths.len() < 64 => {
                scale(r, 1. / 16.)?;
                if brush.is_none() {
                    let b = records.take(39, 24)?;
                    if read_le32_at(b, 8)? != 1 || read_le32_at(b, 12)? != 0 || b[19..] != [0; 5] {
                        return None;
                    }
                    brush = Some(u32::from_be_bytes([0, b[16], b[17], b[18]]));
                }
                records.value(37, 1)?;
                records.value(19, 2)?; // WINDING
                records.take(59, 8)?;
                let d = map.path(&mut records, budget)?;
                records.take(62, 24)?;
                paths.push(Path {
                    d,
                    fill: brush,
                    stroke: None,
                });
                records.value(19, 1)?;
                records.value(37, 0x80000000)?; // stock white brush
                scale(records.take(36, 36)?, 16.)?;
            }
            // Only the destination identity ROP with no source bitmap.
            76 if r.len() == 100 && read_le32_at(r, 40)? == 0x00aa0029 && r[84..] == [0; 16] => {
                break;
            }
            _ => return None,
        }
    }
    records.value(34, u32::MAX)?;
    let eof = records.take(14, 20)?;
    (!paths.is_empty()
        && records.rest.is_empty()
        && records.remaining == 0
        && read_le32_at(eof, 8)? == 0
        && read_le32_at(eof, 16)? == 20)
        .then_some(paths)
}
