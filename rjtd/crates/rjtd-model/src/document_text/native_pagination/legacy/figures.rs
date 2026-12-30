//! Bind checked FDM geometry to its recorded paragraph or text frame. Figure
//! slots are local to one storage, while frame IDs are document-wide.
use super::*;
mod gradient;
use gradient::Shading;
mod grouped;
mod outline;

pub(super) type PageFigures = BTreeMap<usize, Vec<Figure>>;

#[derive(Debug, Clone)]
pub(super) struct Figure {
    id: u16,
    slot: usize,
    stream: usize,
    grouped: bool,
    background: bool,
    shape: Shape,
}

#[derive(Debug, Clone)]
enum Shape {
    Line([f32; 4], f32),
    Outline(outline::Outline),
}

fn check_extent(lo: i32, hi: i32, extent: u32) -> Option<()> {
    let twice = u32::try_from(hi.checked_sub(lo)?).ok()?.checked_mul(5)?;
    (twice > 0 && twice.abs_diff(extent.checked_mul(2)?) <= 3).then_some(())
}

// The index stores x bounds first, then y bounds. Each endpoint is inset
// by four units, half of the checked eight-unit black pen. The rasterized
// reference uses 40 FDM units per millimeter, with rounded frame extents.
fn axis(origin: u32, extent: u32, lo: i32, hi: i32, a: i32, b: i32) -> Option<[f32; 2]> {
    if a.min(b).checked_sub(4)? != lo || a.max(b).checked_add(4)? != hi {
        return None;
    }
    check_extent(lo, hi, extent)?;
    let at = |p: i32| millimeters_to_css_px((origin as f32 + (p - lo) as f32 * 2.5) / 100.0);
    Some([at(a), at(b)])
}

fn command_at(
    vector: &ObjectStreamCandidate,
    offset: usize,
) -> Option<&ObjectFdmVectorCommandCandidate> {
    // Single primitives have no child offset table. The original stream
    // scan emits commands in byte order, including stand-alone ones.
    let commands = vector.fdm_raw_vector_commands();
    let at = commands
        .binary_search_by_key(&Some(offset), |c| c.source_vector_relative_offset())
        .ok()?;
    commands.get(at)
}

fn points(
    vector: &ObjectStreamCandidate,
    entry: &ObjectFdmIndexEntryCandidate,
    [x, y, w, h]: [u32; 4],
) -> Option<[f32; 4]> {
    if entry.kind() != 0x100
        || !entry.valid_vector_offset()
        || entry.vector_len() != 32
        || entry.vector_prefix().get(..16)? != [1, 0, 1, 0x60, 0, 32, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0]
    {
        return None;
    }
    let command = command_at(vector, entry.vector_offset())?;
    let [a, b] = command.path_points() else {
        return None;
    };
    if command.record_len() != 32 || !command.curve_segments().is_empty() || a == b {
        return None;
    }
    let bounds = entry.bbox();
    let [x1, x2] = axis(x, w, bounds.left(), bounds.top(), a.x(), b.x())?;
    let [y1, y2] = axis(y, h, bounds.right(), bounds.bottom(), a.y(), b.y())?;
    Some([x1, y1, x2, y2])
}

pub(super) fn collect(
    doc: &Document,
    sheet: &Sheet,
    anchors: &[FrameAnchor],
) -> Option<PageFigures> {
    let mut sources = doc.raw_streams().iter().filter(|s| s.name() == "/Figure");
    let bytes = sources
        .next()?
        .bytes()
        .strip_prefix(&[0, 1, 0, 4, 0, 2, 0, 1])?;
    let (rows, tail) = bytes.as_chunks::<16>();
    if !tail.is_empty() || rows.is_empty() || sources.next().is_some() {
        return None;
    }
    // The Figure table follows physical type-4 rows. In grouped files
    // IDs may be sparse and word 6 can be shared by a frame and a drawing.
    let all = doc.object_frame_records();
    let ids = all.iter().map(|f| f.object_id()).collect::<BTreeSet<_>>();
    if ids.len() != all.len() {
        return None;
    }
    let serials = all.iter().map(|f| f.object_type()).collect::<BTreeSet<_>>();
    let flat_serials =
        serials.len() == all.len() && serials.into_iter().map(usize::from).eq(1..=all.len());
    let frames = doc
        .object_frame_records()
        .iter()
        .filter(|f| read_be16_at(f.raw_bytes(), 8) == Some(4))
        .collect::<Vec<_>>();
    if frames.len() != rows.len() {
        return None;
    }
    let mut owners = BTreeMap::new();
    for a in anchors {
        if owners.insert(a.id, a).is_some() {
            return None;
        }
    }
    let mut vectors = BTreeMap::new();
    for (i, s) in doc.object_stream_candidates().iter().enumerate() {
        if !s.fdm_index_entry_candidates().is_empty() && vectors.insert(s.path(), (i, s)).is_some()
        {
            return None;
        }
    }
    let mut seen = BTreeSet::new();
    let main_groups = vectors
        .get("/FigureData/main_data/FDMVector")
        .map(|(_, v)| v.fdm_index_entry_candidates())
        .filter(|e| e.first().is_some_and(|x| x.group_slot().is_some()));
    let mut result = PageFigures::new();
    let mut budget = 200_000;
    let mut bindings = frames.into_iter().zip(rows).collect::<Vec<_>>();
    // For one flat page the storage slots give the illustration order.
    // The physical frame sequence can put an opaque backdrop after its
    // foreground. Do not compare slots from different storages.
    if main_groups.is_none() && flat_serials && rows.iter().all(|r| r[6..12] == [0, 0, 0, 0, 0, 1])
    {
        bindings.sort_by_key(|(_, r)| u16::from_be_bytes([r[12], r[13]]));
    }
    for (f, row) in bindings {
        let id = f.object_id();
        // Figure 0100 occurs with both Frame word 7 values in the same
        // page group. A value of 1 there does not imply Figure 0101.
        let flags = read_be16_at(row, 14)?;
        if row[..6] != [6, 1, 0, 12, 0, 0]
            || !matches!(
                (flags, read_be16_at(f.raw_bytes(), 14)?),
                (0x100, 0 | 1) | (0x101, 1)
            )
        {
            return None;
        }
        let group = read_be16_at(row, 10)?;
        let owner = match (read_be16_at(row, 6)?, read_be16_at(row, 8)?) {
            (page, 0) if page.checked_add(1)? == group => None,
            (parent, 1) if group == 1 => Some(parent),
            _ => return None,
        };
        let local = read_be16_at(row, 12)?;
        let slot = usize::from(local);
        if !seen.insert((owner, group, slot)) {
            return None;
        }
        // A nested flat index addresses a separate layout storage. Its
        // origin can lie outside the owning box. Reject that projection
        // independently of the checked main page groups.
        if main_groups.is_some() && owner.is_some() {
            continue;
        }
        let a = owners.get(&id)?;
        if a.parent != owner {
            return None;
        }
        let folder = owner.map_or_else(|| "main_data".to_owned(), |p| format!("layout_data {p}"));
        let base = format!("/FigureData/{folder}");
        let &(stream, v) = vectors.get(format!("{base}/FDMVector").as_str())?;
        let entries = v.fdm_index_entry_candidates();
        let grouped = entries.first()?.group_slot().is_some();
        let index = if grouped {
            // A stacked sheet stores the face number in Figure, while
            // both sets of anchors are on the same physical page.
            let face = sheet
                .middle
                .map_or(a.page, |mid| 1 + usize::from(a.y >= mid));
            if owner.is_some() || usize::from(group) != face {
                return None;
            }
            entries
                .binary_search_by_key(&Some((group, local)), |e| e.group_slot())
                .ok()?
        } else {
            if sheet.middle.is_some()
                || group != 1
                || !flat_serials
                || frame_at(doc, id)?.row_index() != f.row_index()
            {
                return None;
            }
            slot
        };
        let entry = entries.get(index)?;
        if entry.row_index() != index
            || entry.index_path() != format!("{base}/FDMIndex")
            || entry.vector_path() != v.path()
            || !entry.valid_vector_offset()
        {
            return None;
        }
        if grouped {
            if (flags == 0x101) != sheet.middle.is_some() {
                return None;
            }
            let Some(shapes) = grouped::project(doc, sheet, f, a, v, entry) else {
                continue;
            };
            result
                .entry(a.page)
                .or_default()
                .extend(shapes.into_iter().map(|shape| Figure {
                    id,
                    slot,
                    stream,
                    grouped,
                    background: false,
                    shape,
                }));
            continue;
        }
        if entry.kind() != 0x100 {
            let b = entry.bbox();
            check_extent(b.left(), b.top(), u32::from(f.width()))?;
            check_extent(b.right(), b.bottom(), u32::from(f.height()))?;
            if !matches!(
                (owner, entry.kind()),
                (Some(_), 0xa00 | 0xb00) | (None, 0xb00)
            ) {
                continue;
            }
        }
        let raw = f.raw_bytes();
        if read_be16_at(raw, 16)? != 1
            || read_be16_at(raw, 18)? != 1
            || read_be16_at(raw, 22)? != 0
            || read_be16_at(raw, 46)? != 1
            || raw.get(48..)?.iter().any(|b| *b != 0)
        {
            return None;
        }
        let bounds = sheet.frame_bounds(f, a)?;
        let page = result.entry(a.page).or_default();
        let mut add = |shape, background| {
            page.push(Figure {
                id,
                slot,
                stream,
                grouped,
                background,
                shape,
            })
        };
        if entry.kind() == 0x100 {
            add(
                Shape::Line(
                    points(v, entry, bounds)?,
                    hundredth_millimeters_to_css_px(20),
                ),
                false,
            );
        } else if owner.is_some()
            && let Some(mark) = outline::project(v, entry, bounds)
        {
            add(Shape::Outline(mark), false);
        } else if entry.kind() == 0xb00
            && let Some(paths) = recorded_paths(doc, entry, bounds, flags, &mut budget)
        {
            // On a flat bijective frame directory, the first serial
            // precedes both the box fills and the embedded pictures.
            let background = owner.is_none() && f.object_type() == 1;
            for paint in paths {
                let path = paint.path;
                let (stroke, pen) = path
                    .stroke
                    .map_or((None, 0.), |(c, w)| (Some(format!("#{c:06x}")), w));
                add(
                    Shape::Outline(outline::Outline {
                        d: path.d,
                        fill: path.fill.map(|c| format!("#{c:06x}")),
                        stroke,
                        pen,
                        gradient: paint.gradient.map(Shading::Positioned),
                    }),
                    background,
                );
            }
        }
    }
    if let Some(entries) = main_groups
        && entries.len() != seen.iter().filter(|(owner, _, _)| owner.is_none()).count()
    {
        return None;
    }
    Some(result)
}

impl DocumentCore {
    fn figures_on(&self, page: usize) -> &[Figure] {
        self.recorded_layout
            .as_ref()
            .and_then(|l| l.figures.get(&page))
            .map_or(&[], Vec::as_slice)
    }
    pub(crate) fn has_grouped_figures(&self) -> bool {
        self.recorded_layout
            .as_ref()
            .is_some_and(|l| l.figures.values().flatten().any(|f| f.grouped))
    }
    pub(crate) fn push_recorded_figures_svg(
        &self,
        out: &mut String,
        page: usize,
        background: bool,
    ) {
        for (order, line) in self
            .figures_on(page)
            .iter()
            .enumerate()
            .filter(|(_, f)| f.background == background)
        {
            let reference = !line.grouped;
            let ([x1, y1, x2, y2], pen) = match &line.shape {
                Shape::Line(p, pen) => (*p, *pen),
                Shape::Outline(mark) => {
                    let mut fill = mark.fill.as_deref().unwrap_or("none").to_owned();
                    if let Some(shading) = &mark.gradient {
                        let id = format!("fdm-{page}-{order}");
                        shading.push_svg(out, &id, &fill);
                        fill = format!("url(#{id})");
                    }
                    out.push_str(&format!(r##"<path class="rjtd-recorded-outline" data-frame-id="{}" data-vector-index="{}" data-slot="{}" data-decoded="false" data-reference-backed="{reference}" d="{}" fill="{}" stroke="{}" stroke-width="{:.3}"/>"##,line.id,line.stream,line.slot,mark.d,fill,mark.stroke.as_deref().unwrap_or("none"),mark.pen));
                    continue;
                }
            };
            out.push_str(&format!(r##"<line class="rjtd-recorded-connector" data-frame-id="{}" data-vector-index="{}" data-slot="{}" data-decoded="false" data-reference-backed="{reference}" x1="{x1:.3}" y1="{y1:.3}" x2="{x2:.3}" y2="{y2:.3}" stroke="#000000" stroke-width="{pen:.3}"/>"##,line.id,line.stream,line.slot));
        }
    }
    pub(crate) fn push_recorded_figures_layer(
        &self,
        layers: &mut PageLayerOutput,
        page: usize,
        background: bool,
    ) {
        for line in self
            .figures_on(page)
            .iter()
            .filter(|f| f.background == background)
        {
            let reference = !line.grouped;
            let ([x1, y1, x2, y2], pen) = match &line.shape {
                Shape::Line(p, pen) => (*p, *pen),
                Shape::Outline(mark) => {
                    layers.push(|out|out.push_str(&format!(r##"{{"type":"path","projectionKind":"recordedFrameOutline","source":"Frame+Figure+FDMIndex+FDMVector","frameId":{},"objectCandidateIndex":{},"slot":{},"decoded":false,"geometryDecoded":false,"placementProven":false,"referenceBacked":{reference},"d":{},"fillColor":{}{},"strokeColor":{},"strokeWidth":{:.3}}}"##,line.id,line.stream,line.slot,json_string(&mark.d),mark.fill.as_deref().map(json_string).unwrap_or_else(||"null".into()),mark.gradient.as_ref().map(Shading::json).unwrap_or_default(),mark.stroke.as_deref().map(json_string).unwrap_or_else(||"null".into()),mark.pen)));
                    continue;
                }
            };
            layers.push(|out|out.push_str(&format!(r##"{{"type":"line","projectionKind":"recordedFrameConnector","source":"Frame+Figure+FDMIndex+FDMVector","frameId":{},"objectCandidateIndex":{},"slot":{},"decoded":false,"geometryDecoded":false,"placementProven":false,"referenceBacked":{reference},"visible":true,"x1":{x1:.3},"y1":{y1:.3},"x2":{x2:.3},"y2":{y2:.3},"strokeColor":"#000000","strokeWidth":{pen:.3}}}"##,line.id,line.stream,line.slot)));
        }
    }
}

#[test]
fn recorded_connector_keeps_direction_and_checks_the_index_and_frame() {
    let [a, b] = axis(100, 1021, -404, 4, 0, -400).unwrap();
    assert!(a > b);
    assert_eq!(
        axis(100, 20, -4, 4, 0, 0).unwrap(),
        [hundredth_millimeters_to_css_px(110); 2]
    );
    assert!(axis(100, 1023, -404, 4, 0, -400).is_none());
    assert!(axis(100, 1020, -404, 4, 0, -399).is_none());
    assert!(axis(100, 20, i32::MIN, 4, i32::MIN, 0).is_none());
}
