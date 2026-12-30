//! A single sheet of frame anchors, with no editable body text. Each
//! projection is bound by frame ID, not stream order or a matching size.
use crate::*;
use rjtd_core::layout_mark::line_mark::{BASE_UNIT, LineMarkDeltas, terminal_reset};
use std::fmt::Write;

mod emf;
mod figures;

pub(crate) use figures::{RecordedGradient, recorded_paths};

pub(crate) struct Path {
    pub(crate) d: String,
    pub(crate) fill: Option<u32>,
    pub(crate) stroke: Option<(u32, f32)>,
}

struct Drawing {
    frame: u16,
    order: u16,
    source: &'static str,
    index: usize,
    paths: Vec<Path>,
}

pub(crate) struct Poster(Vec<Drawing>);

fn raw<'a>(doc: &'a Document, name: &str) -> Option<&'a [u8]> {
    let mut found = doc.raw_streams().iter().filter(|s| s.name() == name);
    let bytes = found.next()?.bytes();
    found.next().is_none().then_some(bytes)
}

// The body is composed only of checked anchor records and line
// terminators. The last virtual row has no corresponding source word.
fn anchors(doc: &Document) -> Option<BTreeMap<u16, u32>> {
    let flow = doc.document_text_flow()?;
    let body = raw(doc, "/DocumentText")?;
    let line = raw(doc, "/LineMark")?;
    let page = raw(doc, "/PageMark")?;
    let array = LineMarkDeltas::new(line);
    let n = array.complete_count()?.checked_sub(1)?;
    let pitch = u32::from(read_be16_at(page, 54)?);
    let end = flow.source_span().unit_end();
    let (stop, 3) = array.record(n)? else {
        return None;
    };
    // In the older 090b the negative stop may be unrelated to the
    // extent. Require the named payload, every row and the virtual
    // terminator to agree independently. Do not use it as a length.
    let units = end.checked_sub(BASE_UNIT)?;
    let valid_stop = match line.get(..6)? {
        [9, 0x15, 0, 0, 0, 1] => stop == terminal_reset(units),
        [9, 0x0b, 0, 0, 0, 1] => stop < 0 && units < i16::MAX as usize,
        _ => false,
    };
    if !body.starts_with(b"SsmgV.01")
        || body.get(20..28)? != b"TextV.01"
        || flow.source_span().unit_start() != BASE_UNIT
        || read_be32_at(body, 28)? as usize != units
        || !valid_stop
        || !(2..=512).contains(&n)
        || line.len() != 18 + 4 * (n + 1)
        || read_be32_at(line, 6)? as usize != n + 1
        || read_be32_at(line, 10)? as usize != n
        || read_be32_at(line, 14)? as usize != n
        || array.record(n - 1)? != (1, 2)
        || read_be32_at(page, 0)? < 2
        || read_be32_at(page, 4)? != 16
        || read_be32_at(page, 12)? != 0
        || read_be32_at(page, 16)? != 0x10000
        || read_be32_at(page, 20)? != 0
        || read_be32_at(page, 24)? as usize != n - 1
        || pitch == 0
        || pitch != u32::from(read_be16_at(page, 50)?) + u32::from(read_be16_at(page, 40)?)
        || read_be32_at(page, 62)? != pitch * (n - 1) as u32
        || read_be32_at(page, 96)? != 1
        || read_be32_at(page, 100)? != 0x10000
        || read_be32_at(page, 104)? as usize != n
    {
        return None;
    }
    let mut found = BTreeMap::new();
    let mut rows = array.intervals();
    for i in 0..n - 1 {
        let r = rows.next()?;
        let mut unit = r.unit_start;
        let stop = r.unit_end.checked_sub(1)?;
        if read_be16_at(body, 2 * stop)? != 10
            || r.flag_word & !0x8000 != if i == 0 { 3 } else { 2 }
            || (r.flag_word & 0x8000 != 0) != (unit < stop)
        {
            return None;
        }
        while unit < stop {
            let event = flow.record_at(unit)?;
            let id = event.frame_anchor_id()?;
            let suffix = body.get(event.unit_end() * 2..(event.unit_end() + 13) * 2)?;
            if found.len() >= doc.object_frame_records().len()
                || !suffix
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_be_bytes)
                    .eq([28, 1, 7, 0, 0, 1, 29, 2, 30, 5, 0, 1, 31])
                || found.insert(id, i as u32 * pitch).is_some()
            {
                return None;
            }
            unit = event.unit_end() + 13;
        }
        if unit != stop {
            return None;
        }
    }
    (rows.next()?.unit_start == end && found.len() == doc.object_frame_records().len())
        .then_some(found)
}

pub(crate) fn poster_projection(
    doc: &Document,
    layout: PageLayout,
    page: usize,
    mode: WritingMode,
) -> Option<Poster> {
    let embeddings = doc.object_embedding_frames();
    if page != 1
        || mode.is_vertical()
        || !doc.blocks().is_empty()
        || embeddings.is_empty()
        || doc
            .unknown_styles()
            .iter()
            .any(|s| s.name() == Some(PAGE_LAYOUT_STYLE_PATH))
    {
        return None;
    }
    let frames = checked_frame_directory(doc)?;
    if !(1..=64).contains(&frames.len()) || embeddings.len() > frames.len() {
        return None;
    }
    let mut origins = anchors(doc)?;
    let (width, height) = doc.page_size_mm100_candidate()?;
    let dir = raw(doc, EMBEDDING_INFO_PATH)?;
    if (layout.width_px() - hundredth_millimeters_to_css_px(width)).abs() > 0.1
        || (layout.height_px() - hundredth_millimeters_to_css_px(height)).abs() > 0.1
        || read_le32_at(dir, 0)? as usize != embeddings.len()
        || dir.len() != 16 + 160 * embeddings.len()
    {
        return None;
    }
    let mut owners = BTreeMap::new();
    let mut indices = BTreeSet::new();
    for (i, e) in embeddings.iter().enumerate() {
        if e.class_name() != "JS.GraphicText.1"
            || e.row_index() != i
            || e.row_start() != 16 + 160 * i
            || !e.row_prefix().starts_with(&[0, 1, 0, 0, 2, 0, 0, 0])
            || !indices.insert(e.embedding_index())
            || owners.insert(e.frame_ref(), e).is_some()
        {
            return None;
        }
    }
    let mut paths = Vec::new();
    let mut orders = BTreeSet::new();
    let mut budget = 200_000;
    let mut figures = Vec::new();
    for f in frames {
        let id = f.object_id();
        let anchor = origins.remove(&id)?;
        let r = f.raw_bytes();
        let order = f.object_type();
        if f.record_kind() != 0x102
            || f.declared_record_bytes() != 56
            || f.record_len() != 60
            || !orders.insert(order)
            || order == 0
            || usize::from(order) > frames.len()
            || f.width() == 0
            || f.height() == 0
            || read_be16_at(r, 34)? != 0
            || read_be16_at(r, 38)? != 0
        {
            return None;
        }
        match read_be16_at(r, 8)? {
            1 => {
                let e = owners.remove(&u32::from(id))?;
                if read_be16_at(r, 16)? != 2
                    || read_be16_at(r, 26)? != 0
                    || read_be16_at(r, 30)? != 0
                    || f.width() != e.primary_width()
                    || f.height() != e.primary_height()
                    || u32::from(f.width()) != e.frame_width()
                    || u32::from(f.height()) != e.frame_height()
                    || u32::from(f.x()) + e.frame_width() > width
                    || u32::from(f.y()) + e.frame_height() > height
                {
                    return None;
                }
                let index = e.embedding_index();
                let data = raw(
                    doc,
                    &format!("/EmbedItems/Embedding {index}/EmbeddedPressForPOP"),
                )?;
                paths.push(Drawing {
                    frame: id,
                    order,
                    source: "EmbeddedPressForPOP",
                    index,
                    paths: emf::paths(data, f, &mut budget)?,
                });
            }
            4 => figures.push((f, anchor)),
            _ => return None,
        }
    }
    if !owners.is_empty() || !origins.is_empty() {
        return None;
    }
    if !figures.is_empty() {
        paths.extend(figures::project(doc, &figures, &mut budget)?);
    }
    paths.sort_by_key(|p| p.order);
    Some(Poster(paths))
}

impl Poster {
    pub(crate) fn push_svg(&self, svg: &mut String) {
        for drawing in &self.0 {
            let Drawing {
                frame,
                source,
                index,
                order,
                ..
            } = drawing;
            let _ = write!(
                svg,
                r#"<g class="rjtd-poster" data-source="{source}" data-frame-id="{frame}" data-source-index="{index}" data-order="{order}" data-decoded="false">"#
            );
            for path in &drawing.paths {
                let fill = path
                    .fill
                    .map_or_else(|| "none".into(), |c| format!("#{c:06x}"));
                let _ = write!(svg, r#"<path fill="{fill}" "#);
                if let Some((color, width)) = path.stroke {
                    let _ = write!(svg, r##"stroke="#{color:06x}" stroke-width="{width:.3}" "##);
                }
                let _ = write!(svg, r#"d="{}"/>"#, path.d);
            }
            svg.push_str("</g>");
        }
    }

    pub(crate) fn push_layers(&self, layers: &mut PageLayerOutput) {
        for Drawing {
            frame,
            source,
            index,
            order,
            paths,
        } in &self.0
        {
            for p in paths {
                layers.push(|out| {
                    let color=|c:Option<u32>|c.map_or_else(||"null".into(), |c|format!(r##""#{c:06x}""##));
                    let fill=color(p.fill);
                    let stroke=color(p.stroke.map(|(c,_)|c));
                    let width=p.stroke.map_or(0.,|(_,w)|w);
                    let _=write!(out,r#"{{"type":"path","projectionKind":"posterFrame","source":"{source}","frameId":{frame},"sourceIndex":{index},"order":{order},"decoded":false,"geometryDecoded":false,"placementProven":false,"fillColor":{fill},"strokeColor":{stroke},"strokeWidth":{width:.3},"d":{}}}"#,json_string(&p.d));
                });
            }
        }
    }
}
