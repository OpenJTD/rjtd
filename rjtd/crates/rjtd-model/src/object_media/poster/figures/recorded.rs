//! The flat-index profile binds an entire illustration to a recorded
//! frame. Its order and child tables are independent of the poster profile.
use super::*;

pub(crate) struct Painted {
    pub(crate) path: Path,
    pub(crate) gradient: Option<RecordedGradient>,
}

pub(crate) fn recorded_paths(
    doc: &Document,
    entry: &ObjectFdmIndexEntryCandidate,
    [x, y, _, _]: [u32; 4],
    flags: u16,
    budget: &mut usize,
) -> Option<Vec<Painted>> {
    let data = raw(doc, entry.vector_path())?;
    let bytes = data.get(entry.vector_offset()..entry.next_vector_offset())?;
    let b = entry.bbox();
    if entry.kind() != 0xb00
        || entry.group_slot().is_some()
        || !bytes.starts_with(entry.vector_prefix())
        || !matches!(
            (flags, read_be16_at(bytes, 0)?),
            (0x100, 0x100 | 0x200) | (0x101, 0x140 | 0xff40)
        )
        || bytes.get(2..4)? != [11, 96]
        || usize::from(read_be16_at(bytes, 4)?) != bytes.len()
        || bytes.get(8..20)? != [0, 0, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0]
        || [
            read_i32_be_at(bytes, 20)?,
            read_i32_be_at(bytes, 24)?,
            read_i32_be_at(bytes, 28)?,
            read_i32_be_at(bytes, 32)?,
        ] != [b.left(), b.right(), b.top(), b.bottom()]
    {
        return None;
    }
    let map = Map {
        bounds: b,
        origin: [i32::try_from(x).ok()?, i32::try_from(y).ok()?],
    };
    let mut paths = Vec::new();
    for p in children(bytes, 52, 0)? {
        if p.starts_with(&[255, 0, 0, 96]) {
            // One stored point with no segment. Check the address and
            // preserve its raw command, but do not invent a painted line.
            if p.len() != 24 || !matches!(read_be16_at(p, 6)?, 0 | 0x100) || p[8..16] != [0; 8] {
                return None;
            }
            map.point(read_i32_be_at(p, 16)?, read_i32_be_at(p, 20)?, false)?;
            continue;
        }
        if p.starts_with(&[255, 0, 10, 96]) {
            // Pattern 0x15 stores the ground ink second. Its stipple
            // remains unprojected, as does the hatch in pattern 0x16.
            let fill = color(p, if p.get(12) == Some(&21) { 40 } else { 36 })?;
            let (children, gradient) = filled_children(&map, p)?;
            for child in children {
                paths.push(Painted {
                    path: primitive(&map, child, Some(fill), budget)?,
                    gradient: gradient.clone(),
                });
            }
        } else {
            paths.push(Painted {
                path: primitive(&map, p, None, budget)?,
                gradient: None,
            });
        }
    }
    (!paths.is_empty()).then_some(paths)
}

#[derive(Debug, Clone)]
pub(crate) struct RecordedGradient {
    pub(crate) from: [f64; 2],
    pub(crate) to: [f64; 2],
    pub(crate) radial: bool,
    pub(crate) stops: Vec<(u16, u32)>,
}

// The effect offset follows all path offsets. Multiple children share
// the paint in figure coordinates, not in each child's bounding box.
fn filled_children<'a>(
    map: &Map,
    p: &'a [u8],
) -> Option<(Vec<&'a [u8]>, Option<RecordedGradient>)> {
    match p.get(8..20)? {
        [0, 0, 0, 0, 0, 0, 0, 0, 2 | 8 | 9 | 10, 0, 0, 0]
        | [0, 0, 0, 0, 21, 0, 0, 0, 8, 0, 0, 0]
        | [0, 0, 0, 0, 22, 0, 0, 0, 9, 0, 0, 0] => Some((children(p, 44, 0)?, None)),
        [0, 0, 0, 0, 0, 1, 0, 0, 4 | 6 | 12 | 14, 0, 34 | 40 | 42, 0] => {
            let count = usize::from(read_be16_at(p, 6)?);
            let offset = usize::from(read_be16_at(p, 44 + 2 * count)?);
            let (body, effect) = p.split_at_checked(offset)?;
            if !matches!(
                (read_be16_at(effect, 0)?, effect.len()),
                (1, 32) | (2, 40 | 46 | 52 | 58)
            ) || usize::from(read_be16_at(effect, 2)?) != effect.len()
            {
                return None;
            }
            let stops = stops(p, effect)?;
            let gradient = gradient(map, p, effect, stops);
            Some((children(body, 44, 2)?, gradient))
        }
        _ => None,
    }
}

fn stops(p: &[u8], effect: &[u8]) -> Option<Vec<(u16, u32)>> {
    let mut stops = vec![(0, color(p, 36)?)];
    if effect.len() > 32 {
        let n = usize::from(read_be16_at(effect, 32)?);
        let (parts, tail) = effect.get(34..)?.as_chunks::<6>();
        if !tail.is_empty() || parts.len() + 2 != n {
            return None;
        }
        for part in parts {
            let offset = read_be16_at(part, 0)?;
            if offset <= stops.last()?.0 || offset >= 100 {
                return None;
            }
            stops.push((offset, color(part, 2)?));
        }
    }
    stops.push((100, color(p, 40)?));
    Some(stops)
}

// A projection of two observed paint profiles. If the effect includes
// additional transforms, keep the base fill and original source data.
fn gradient(
    map: &Map,
    p: &[u8],
    effect: &[u8],
    stops: Vec<(u16, u32)>,
) -> Option<RecordedGradient> {
    if !matches!((p[16], p[18]), (4 | 12, 34) | (12, 40)) || effect.get(20..32)? != [0; 12] {
        return None;
    }
    let x = read_i32_be_at(p, 20)?;
    let y = read_i32_be_at(p, 24)?;
    let right = read_i32_be_at(p, 28)?;
    let bottom = read_i32_be_at(p, 32)?;
    map.point(x, y, false)?;
    map.point(right, bottom, false)?;
    let at = |i| {
        let a = x.checked_add(read_i32_be_at(effect, i)?)?;
        let b = y.checked_add(read_i32_be_at(effect, i + 4)?)?;
        if !(x..=right).contains(&a) || !(y..=bottom).contains(&b) {
            return None;
        }
        map.point(a, b, false)
    };
    let from = at(4)?;
    let to = at(12)?;
    (from != to).then_some(RecordedGradient {
        from,
        to,
        radial: p[18] == 40,
        stops,
    })
}

fn primitive(map: &Map, p: &[u8], fill: Option<u32>, budget: &mut usize) -> Option<Path> {
    let marker: [u8; 4] = p.get(..4)?.try_into().ok()?;
    let [prefix @ (0 | 255), 0, kind, 96] = marker else {
        return None;
    };
    if prefix == 0 && fill.is_none()
        || !matches!(
            (kind, read_be16_at(p, 6)?),
            (1 | 4, 0)
                | (4, 2)
                | (6, 0 | 4 | 8 | 0x88)
                | (9, 0x15 | 0x20 | 0x60 | 0xa0 | 0xc0 | 0xe0)
        )
        || read_be16_at(p, 14)? != 0
    {
        return None;
    }
    let units = read_be16_at(p, 8)?;
    let stroke = match units {
        0 if fill.is_some() => None,
        0 | 8 | 16 => Some((
            color(p, 10)?,
            millimeters_to_css_px(f32::from(units.max(1)) / 40.),
        )),
        _ => return None,
    };
    let d = map.geometry(p, marker, budget, true)?;
    Some(Path { d, fill, stroke })
}

#[test]
fn recorded_flat_paths_check_extent_child_partition_and_budget() {
    let map = Map {
        bounds: ObjectFdmIndexBbox::new(0, 40, 0, 30),
        origin: [0, 0],
    };
    let mut data = [0u8; 86];
    data[7] = 1;
    data[53] = 54;
    data[54..64].copy_from_slice(&[255, 0, 1, 96, 0, 32, 0, 0, 0, 8]);
    data[81] = 40;
    data[85] = 30;
    let p = children(&data, 52, 0).unwrap()[0];
    assert!(primitive(&map, p, None, &mut 1).is_none());
    let mut budget = 2;
    let line = primitive(&map, p, None, &mut budget).unwrap();
    assert!(line.d.starts_with("M 0.000 0.000 L ") && line.stroke.is_some());
    assert_eq!(budget, 0);
    data[85] = 31;
    assert!(primitive(&map, &data[54..], None, &mut 2).is_none());
    data[53] = 52;
    assert!(children(&data, 52, 0).is_none());
    data[53] = 54;
    assert!(children(&data[..85], 52, 0).is_none());
    data[59] = 30;
    assert!(children(&data, 52, 0).is_none());
}

#[test]
fn recorded_gradient_rejects_inconsistent_stops_and_unknown_transform() {
    let mut fill = [0u8; 44];
    fill[16] = 12;
    fill[18] = 40;
    fill[31] = 100;
    fill[35] = 100;
    fill[39] = 255;
    fill[41] = 255;
    let mut effect = [0u8; 46];
    effect[7] = 50;
    effect[11] = 50;
    effect[33] = 4;
    effect[35] = 25;
    effect[38] = 255;
    effect[41] = 80;
    let valid = stops(&fill, &effect).unwrap();
    assert_eq!(
        valid,
        [(0, 0xff0000), (25, 0x00ff00), (80, 0), (100, 0x0000ff)]
    );
    let map = Map {
        bounds: ObjectFdmIndexBbox::new(0, 100, 0, 100),
        origin: [0, 0],
    };
    assert!(
        gradient(&map, &fill, &effect, valid.clone())
            .unwrap()
            .radial
    );
    effect[20] = 1;
    assert!(gradient(&map, &fill, &effect, valid).is_none());
    effect[41] = 25;
    assert!(stops(&fill, &effect).is_none());
    effect[41] = 101;
    assert!(stops(&fill, &effect).is_none());
    effect[41] = 80;
    effect[33] = 5;
    assert!(stops(&fill, &effect).is_none());
}
