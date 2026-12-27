//! Bind a plain FDM line to its recorded paragraph or text frame. Figure
//! slots are local to one storage, while frame IDs are document-wide.
use super::*;

pub(super) type PageConnectors = BTreeMap<usize, Vec<Connector>>;

#[derive(Debug, Clone)]
pub(super) struct Connector {
    id: u16,
    slot: usize,
    stream: usize,
    points: [f32; 4],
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
    // Single primitives have no child offset table. The original stream
    // scan emits commands in byte order, including stand-alone ones.
    let commands = vector.fdm_raw_vector_commands();
    let at = commands
        .binary_search_by_key(&Some(entry.vector_offset()), |c| {
            c.source_vector_relative_offset()
        })
        .ok()?;
    let command = &commands[at];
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
) -> Option<PageConnectors> {
    let mut sources = doc.raw_streams().iter().filter(|s| s.name() == "/Figure");
    let bytes = sources
        .next()?
        .bytes()
        .strip_prefix(&[0, 1, 0, 4, 0, 2, 0, 1])?;
    let (rows, tail) = bytes.as_chunks::<16>();
    if !tail.is_empty() || rows.is_empty() || sources.next().is_some() {
        return None;
    }
    // Frame word 6 is a permutation across all kinds of objects. The
    // Figure table follows physical type-4 rows, not that permutation.
    let all = doc.object_frame_records();
    let serials = all.iter().map(|f| f.object_type()).collect::<BTreeSet<_>>();
    if serials.len() != all.len() || !serials.into_iter().map(usize::from).eq(1..=all.len()) {
        return None;
    }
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
    let mut result = PageConnectors::new();
    for (f, row) in frames.into_iter().zip(rows) {
        let id = f.object_id();
        let frame = frame_at(doc, id)?;
        if frame.row_index() != f.row_index()
            || row[..6] != [6, 1, 0, 12, 0, 0]
            || read_be16_at(row, 10)? != 1
            || read_be16_at(row, 14)? != 0x100
        {
            return None;
        }
        let owner = match (read_be16_at(row, 6)?, read_be16_at(row, 8)?) {
            (0, 0) => None,
            (parent, 1) => Some(parent),
            _ => return None,
        };
        let slot = usize::from(read_be16_at(row, 12)?);
        if !seen.insert((owner, slot)) {
            return None;
        }
        let a = owners.get(&id)?;
        if a.parent != owner {
            return None;
        }
        let folder = owner.map_or_else(|| "main_data".to_owned(), |p| format!("layout_data {p}"));
        let base = format!("/FigureData/{folder}");
        let &(stream, v) = vectors.get(format!("{base}/FDMVector").as_str())?;
        let entry = v.fdm_index_entry_candidates().get(slot)?;
        if entry.row_index() != slot
            || entry.index_path() != format!("{base}/FDMIndex")
            || entry.vector_path() != v.path()
        {
            return None;
        }
        if !entry.valid_vector_offset() {
            return None;
        }
        if entry.kind() != 0x100 {
            let b = entry.bbox();
            check_extent(b.left(), b.top(), u32::from(f.width()))?;
            check_extent(b.right(), b.bottom(), u32::from(f.height()))?;
            continue;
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
        let points = points(v, entry, sheet.frame_bounds(f, a)?)?;
        result.entry(a.page).or_default().push(Connector {
            id,
            slot,
            stream,
            points,
        });
    }
    Some(result)
}

impl DocumentCore {
    fn connectors_on(&self, page: usize) -> &[Connector] {
        self.recorded_layout
            .as_ref()
            .and_then(|l| l.connectors.get(&page))
            .map_or(&[], Vec::as_slice)
    }
    pub(crate) fn push_recorded_connectors_svg(&self, out: &mut String, page: usize) {
        let pen = hundredth_millimeters_to_css_px(20);
        for line in self.connectors_on(page) {
            let [x1, y1, x2, y2] = line.points;
            out.push_str(&format!(r##"<line class="rjtd-recorded-connector" data-frame-id="{}" data-vector-index="{}" data-slot="{}" data-decoded="false" data-reference-backed="true" x1="{x1:.3}" y1="{y1:.3}" x2="{x2:.3}" y2="{y2:.3}" stroke="#000000" stroke-width="{pen:.3}"/>"##,line.id,line.stream,line.slot));
        }
    }
    pub(crate) fn push_recorded_connectors_layer(&self, layers: &mut PageLayerOutput, page: usize) {
        let pen = hundredth_millimeters_to_css_px(20);
        for line in self.connectors_on(page) {
            let [x1, y1, x2, y2] = line.points;
            layers.push(|out|out.push_str(&format!(r##"{{"type":"line","projectionKind":"recordedFrameConnector","source":"Frame+Figure+FDMIndex+FDMVector","frameId":{},"objectCandidateIndex":{},"slot":{},"decoded":false,"geometryDecoded":false,"placementProven":false,"referenceBacked":true,"visible":true,"x1":{x1:.3},"y1":{y1:.3},"x2":{x2:.3},"y2":{y2:.3},"strokeColor":"#000000","strokeWidth":{pen:.3}}}"##,line.id,line.stream,line.slot)));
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
