//! Checked outline snapshots for the older JSFart.Art.2 embeddings.
//! The editable JSFart stream stays opaque. Placement and paint use the
//! cached vector preview and remain reference-backed candidates.
use super::*;

#[derive(Clone, Debug)]
enum Fill {
    Solid(u32),
    SourceColor(u32),
    Linear {
        inferred_spacing: bool,
        axis: [i32; 4],
        stops: Vec<(u32, u32)>,
    },
}

#[derive(Clone, Debug)]
struct Paint {
    fill: Fill,
    stroke: u32,
    width: u32,
}

fn color(value: u32) -> String {
    let [r, g, b, _] = value.to_le_bytes();
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl Fill {
    fn basis(&self) -> &'static str {
        match self {
            Self::Solid(_) => "solid",
            Self::SourceColor(_) => "foreground-only",
            Self::Linear {
                inferred_spacing: true,
                ..
            } => "palette-even-spacing",
            Self::Linear { .. } => "linear-preview",
        }
    }
    fn read(w: &[u32]) -> Option<Self> {
        match w {
            [28, 16, c, _, 0, 16 | 32, 0, 0, 0] if *c <= 0xffffff => return Some(Self::Solid(*c)),
            [_, 16, _, _, 3, 0, 0, 0, 28, 1..=3, 0, ..] if w.len() >= 30 && w[24] == 64 => {}
            _ => return None,
        }
        let count = usize::try_from(w[25]).ok()?;
        if !(2..=10).contains(&count) || w.len() != 26 + 2 * count {
            return None;
        }
        let mut stops = Vec::with_capacity(count);
        for &[position, color] in w[26..].as_chunks::<2>().0 {
            if position > 100 || color > 0xffffff {
                return None;
            }
            stops.push((position, color));
        }
        if stops.first()?.0 != 0 || stops.last()?.0 != 100 {
            return None;
        }
        if stops.iter().all(|&(_, c)| c == stops[0].1) {
            return Some(Self::Solid(stops[0].1));
        }
        // The first two colors are independently present in the header
        // for two-stop fills. Complex stop order is not decoded.
        if count == 2 && (w[2], w[3]) != (stops[0].1, stops[1].1) {
            return None;
        }
        let axis = [w[11] as i32, w[12] as i32, w[13] as i32, w[14] as i32];
        if w[9] != 1 {
            // The two non-linear fills here have coincident axis points.
            // Keep only the explicit foreground ink, flagged as a flat preview.
            return (count == 2 && axis[..2] == axis[2..]).then_some(Self::SourceColor(w[2]));
        }
        if axis[..2] == axis[2..] {
            return None;
        }
        let inferred_spacing = !stops.windows(2).all(|p| p[0].0 <= p[1].0);
        if inferred_spacing {
            // The eight-color preset has no monotone offset table. Retain
            // its palette order for a reference-backed preview.
            if w[3] != u32::MAX || count != 8 {
                return None;
            }
            for (i, s) in stops.iter_mut().enumerate() {
                s.0 = (i * 100 / (count - 1)) as u32;
            }
        }
        Some(Self::Linear {
            axis,
            stops,
            inferred_spacing,
        })
    }
}

fn paint(path: &ObjectEmbeddedPressVectorPathCandidate) -> Option<Paint> {
    let mut records = path
        .state_records()
        .iter()
        .rev()
        .filter(|s| matches!(s.record_type(), 0x70 | 0x82));
    let stroke = records.next()?;
    let fill = records.next()?;
    if stroke.record_type() != 0x70
        || fill.record_type() != 0x82
        || fill.payload().len() > 184
        || stroke.payload().len() > 52
    {
        return None;
    }
    let s = stroke.payload_le32_words();
    if !matches!(
        s.as_slice(),
        [28, 17, _, 0, 0, 0, 0, 0, 0] | [44, 17, _, _, 0, 0, 0, 28, ..]
    ) || s[2] > 0xffffff
        || s[3] > 100
    {
        return None;
    }
    Some(Paint {
        fill: Fill::read(&fill.payload_le32_words())?,
        stroke: s[2],
        width: s[3],
    })
}

#[derive(Debug, Clone)]
pub(super) struct Artwork {
    paints: Vec<(usize, Paint)>,
    pub(super) decoration: Vec<FrameRectangle>,
}

impl Artwork {
    pub(super) fn read(
        s: &ObjectEmbeddedPressSnapshotCandidate,
        e: &ObjectEmbeddingFrameCandidate,
        decoration: Vec<FrameRectangle>,
    ) -> Option<Self> {
        if !s.complete_vector_records
            || (s.width(), s.height())
                != (u32::from(e.primary_width()), u32::from(e.primary_height()))
        {
            return None;
        }
        let mut paints = Vec::new();
        for (i, path) in s.vector_paths().iter().enumerate() {
            use ObjectEmbeddedPressVectorPathCommandCandidate::{Close, CubicTo, MoveTo};
            let mut open = false;
            let mut curves = 0;
            for c in path.commands() {
                match c {
                    MoveTo { .. } if !open => {
                        open = true;
                        curves = 0;
                    }
                    CubicTo { .. } if open => curves += 1,
                    Close if open && curves != 0 => open = false,
                    _ => return None,
                }
            }
            if open || curves == 0 {
                return None;
            }
            if !path.state_records().is_empty() {
                let paint = paint(path)?;
                // Rotated gradients can project beyond the viewport, but
                // cannot use unbounded coordinates from malformed records.
                if let Fill::Linear { axis, .. } = &paint.fill
                    && axis
                        .iter()
                        .any(|n| n.unsigned_abs() > s.width().max(s.height()) * 2)
                {
                    return None;
                }
                paints.push((i, paint));
            } else if path.kind() != ObjectEmbeddedPressVectorPathKind::Texture || paints.is_empty()
            {
                return None;
            }
        }
        (!paints.is_empty()).then_some(Self { paints, decoration })
    }

    pub(super) fn paths(&self, p: &Picture, doc: &Document, mut emit: impl FnMut(Path<'_>)) {
        let Some(s) = doc
            .object_stream_candidates()
            .get(p.stream)
            .and_then(|v| v.embedded_press_snapshot_candidate())
        else {
            return;
        };
        let [x, y, w, h] = p.bbox.map(hundredth_millimeters_to_css_px);
        let sx = w / s.width() as f32;
        let sy = h / s.height() as f32;
        let mut index = 0;
        for (i, path) in s.vector_paths().iter().enumerate() {
            if self.paints.get(index + 1).is_some_and(|(j, _)| *j == i) {
                index += 1;
            }
            let paint = &self.paints[index].1;
            let Some(d) = embedded_press_vector_path_data(path, x, y, sx, sy) else {
                continue;
            };
            let axis = match &paint.fill {
                Fill::Linear {
                    axis: [x1, y1, x2, y2],
                    ..
                } => Some([
                    x + *x1 as f32 * sx,
                    y + *y1 as f32 * sy,
                    x + *x2 as f32 * sx,
                    y + *y2 as f32 * sy,
                ]),
                _ => None,
            };
            emit(Path {
                p,
                paint,
                d,
                axis,
                width: paint.width as f32 * (sx + sy) * 0.5,
                index: i,
            });
        }
    }
}

pub(super) struct Path<'a> {
    p: &'a Picture,
    paint: &'a Paint,
    d: String,
    axis: Option<[f32; 4]>,
    width: f32,
    index: usize,
}

impl Path<'_> {
    pub(super) fn svg(self, svg: &mut String) {
        let basis = self.paint.fill.basis();
        let fill = match &self.paint.fill {
            Fill::Solid(c) | Fill::SourceColor(c) => color(*c),
            Fill::Linear { stops, .. } => {
                let Some([mut x1, mut y1, x2, y2]) = self.axis else {
                    return;
                };
                // PDF axial shadings pad the stops. Spell out the first
                // reflected interval when a two-color axis starts inside
                // the picture. SVG reflection of this longer ramp remains
                // identical, and the layer tree retains the original axis.
                let [x, y, w, h] = self.p.bbox.map(hundredth_millimeters_to_css_px);
                let (dx, dy) = (x2 - x1, y2 - y1);
                let near_x = if dx < 0. { x + w } else { x };
                let near_y = if dy < 0. { y + h } else { y };
                let reflected;
                let mut stops = stops.as_slice();
                if let &[(0, a), (100, b)] = stops
                    && (near_x - x1) * dx + (near_y - y1) * dy < 0.
                {
                    x1 -= dx;
                    y1 -= dy;
                    reflected = [(0, b), (50, a), (100, b)];
                    stops = &reflected;
                }
                let id = format!("rjtd-art-{}-{}", self.p.frame, self.index);
                svg.push_str(&format!(r#"<defs><linearGradient id="{id}" gradientUnits="userSpaceOnUse" spreadMethod="reflect" x1="{x1:.3}" y1="{y1:.3}" x2="{x2:.3}" y2="{y2:.3}">"#));
                for &(offset, c) in stops {
                    svg.push_str(&format!(
                        r#"<stop offset="{offset}%" stop-color="{}"/>"#,
                        color(c)
                    ));
                }
                svg.push_str("</linearGradient></defs>");
                format!("url(#{id})")
            }
        };
        svg.push_str(&format!(r#"<path class="rjtd-recorded-art" data-frame-id="{}" data-embedding-index="{}" data-path-index="{}" data-decoded="false" data-reference-backed="true" data-paint-decoded="false" data-paint-basis="{basis}" d="{}" fill="{fill}" fill-rule="nonzero" stroke="{}" stroke-width="{:.3}"/>"#,self.p.frame,self.p.embedding,self.index,self.d,color(self.paint.stroke),self.width));
    }
    pub(super) fn layer(self, out: &mut String) {
        let basis = self.paint.fill.basis();
        let fill = match &self.paint.fill {
            Fill::Solid(c) | Fill::SourceColor(c) => format!(r#""fillColor":"{}""#, color(*c)),
            Fill::Linear { stops, .. } => {
                let Some([x1, y1, x2, y2]) = self.axis else {
                    return;
                };
                let items = stops
                    .iter()
                    .map(|&(o, c)| {
                        format!(
                            r#"{{"offset":{:.2},"color":"{}"}}"#,
                            o as f32 / 100.,
                            color(c)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                format!(
                    r#""linearGradient":{{"spreadMethod":"reflect","x1":{x1:.3},"y1":{y1:.3},"x2":{x2:.3},"y2":{y2:.3},"stops":[{items}]}}"#
                )
            }
        };
        out.push_str(&format!(r#"{{"type":"path","projectionKind":"recordedArtwork","source":"Frame+EmbeddingInfo+EmbeddedPress","frameId":{},"embeddingIndex":{},"objectCandidateIndex":{},"pathIndex":{},"referenceBacked":true,"paintDecoded":false,"paintBasis":"{basis}","decoded":false,"geometryDecoded":false,"placementProven":false,"d":{},"fillRule":"nonzero",{fill},"strokeColor":"{}","strokeWidth":{:.3}}}"#,self.p.frame,self.p.embedding,self.p.stream,self.index,json_string(&self.d),color(self.paint.stroke),self.width));
    }
}

pub(super) fn frame_styles(doc: &Document) -> BTreeMap<u16, &[u8]> {
    let Some(data) = raw_stream_bytes(doc, "/EmbedFrame")
        .and_then(|b| b.strip_prefix(&[0, 1, 0, 4, 0, 1, 0, 1]))
    else {
        return BTreeMap::new();
    };
    let (records, tail) = data.as_chunks::<100>();
    if !tail.is_empty() {
        return BTreeMap::new();
    }
    let mut rows = records.iter();
    let mut result = BTreeMap::new();
    for f in doc
        .object_frame_records()
        .iter()
        .filter(|f| read_be16_at(f.raw_bytes(), 8) == Some(1))
    {
        let Some(row) = rows.next() else {
            return BTreeMap::new();
        };
        if row[..4] != [4, 1, 0, 84]
            || row[88..92] != [4, 3, 0, 8]
            || result.insert(f.object_id(), row.as_slice()).is_some()
        {
            return BTreeMap::new();
        }
    }
    if rows.next().is_some() {
        return BTreeMap::new();
    }
    result
}

pub(super) fn decoration(
    style: Option<&[u8]>,
    id: u16,
    [x, y, w, h]: [u32; 4],
) -> Vec<FrameRectangle> {
    let mut result = Vec::new();
    let Some(row) = style else {
        return result;
    };
    let fill = match row.get(68..88) {
        Some([0, 0, 0, 0, 0, 15, 1, 0, 0, 1, 15, 0, 0, 0, 0, 1, 0, 0, 0, 0]) => false,
        Some([0, 1, 0, 0, 0, 15, 1, 0, 0, 1, 15, 0, 0, 0, 0, 1, 0, 0, 0, 1]) => true,
        _ => return result,
    };
    let (Some(stroke), Some(outline), Some(bg)) = (
        read_be32_at(row, 8),
        read_be32_at(row, 24),
        read_be32_at(row, 96),
    ) else {
        return result;
    };
    if stroke == 0
        || stroke >= w.min(h)
        || outline > 0xffffff
        || bg > 0xffffff
        || read_be32_at(row, 92) != Some(u32::from(fill))
    {
        return result;
    }
    let px = hundredth_millimeters_to_css_px;
    if fill {
        result.push(FrameRectangle {
            effect: FrameEffect::Solid,
            id,
            bounds: [x, y, w, h].map(px),
            color: color(bg),
            radius: 0.,
            stroke: None,
        });
    }
    let half = px(stroke) * 0.5;
    result.push(FrameRectangle {
        effect: FrameEffect::Solid,
        id,
        bounds: [px(x) + half, px(y) + half, px(w - stroke), px(h - stroke)],
        color: color(outline),
        radius: 0.,
        stroke: Some(px(stroke)),
    });
    result
}

#[test]
fn recorded_art_rejects_truncated_or_conflicting_gradient_records() {
    let mut row = [0; 30];
    row[..5].copy_from_slice(&[112, 16, 255, 0x339900, 3]);
    row[8..10].copy_from_slice(&[28, 1]);
    row[14] = 100;
    row[24..].copy_from_slice(&[64, 2, 0, 255, 100, 0x339900]);
    assert_eq!(Fill::read(&row).unwrap().basis(), "linear-preview");
    assert!(Fill::read(&row[..29]).is_none());
    row[29] = 1;
    assert!(Fill::read(&row).is_none());
    row[29] = 0x339900;
    row[9] = 3;
    assert!(Fill::read(&row).is_none());
    row[14] = 0;
    assert_eq!(Fill::read(&row).unwrap().basis(), "foreground-only");
    row[25] = u32::MAX;
    assert!(Fill::read(&row).is_none());
}
