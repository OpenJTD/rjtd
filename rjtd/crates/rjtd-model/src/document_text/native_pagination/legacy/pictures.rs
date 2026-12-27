//! Legacy picture ownership is independent of stream order. Resolve the
//! reference on a physical row through Frame and EmbeddingInfo to one
//! bounded Contents payload. Never follow an embedded external path.
use super::*;

pub(super) fn panel_image_height(
    doc: &Document,
    id: u16,
    row: &ShanaiLanLineMarkInterval,
) -> Option<u32> {
    let frame = frame_at(doc, id)?;
    let raw = raw_stream_bytes(doc, "/DocumentText")?.get(row.unit_start * 2..row.unit_end * 2)?;
    if read_be16_at(frame.raw_bytes(), 8)? != 1
        || row.flag_word != 0x8002
        || frame.x() != 0
        || frame.y() != 0
        || read_be16_at(frame.raw_bytes(), 16)? != 0
        || raw.len() != 56
        || !raw[28..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|u| u16::from_be_bytes(*u))
            .eq([28, 1, 7, 0, 0, 1, 29, 2, 30, 5, 0, 1, 31, 10])
    {
        return None;
    }
    Some(u32::from(frame.height()))
}

#[derive(Debug, Clone)]
struct Picture {
    frame: u16,
    embedding: usize,
    stream: usize,
    payload: usize,
    bbox: [u32; 4],
}

#[derive(Debug, Clone, Default)]
pub(super) struct RecordedPictures {
    pages: BTreeMap<usize, Vec<Picture>>,
    streams: BTreeSet<usize>,
    frames: BTreeSet<u16>,
}

impl RecordedPictures {
    pub(super) fn collect(doc: &Document, sheet: &Sheet, anchors: &[FrameAnchor]) -> Self {
        let mut result = Self::default();
        if anchors.is_empty() || doc.object_embedding_frames().is_empty() {
            return result;
        }
        let mut owners = BTreeMap::new();
        for a in anchors {
            owners
                .entry(a.id)
                .and_modify(|v| *v = None)
                .or_insert(Some(a));
        }
        let mut streams = BTreeMap::new();
        for (i, s) in doc.object_stream_candidates().iter().enumerate() {
            streams
                .entry(s.path())
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
        let mut refs = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for e in doc.object_embedding_frames() {
            if !refs.insert(e.frame_ref()) || !ids.insert(e.embedding_index()) {
                return Self::default();
            }
        }
        for e in doc.object_embedding_frames() {
            if e.class_name() != "JS.PictureCtrl.1" {
                continue;
            }
            let Ok(id) = u16::try_from(e.frame_ref()) else {
                continue;
            };
            let Some(Some(anchor)) = owners.get(&id) else {
                continue;
            };
            let path = format!("/EmbedItems/Embedding {}/Contents", e.embedding_index());
            let Some(&Some(stream)) = streams.get(path.as_str()) else {
                continue;
            };
            let Some(picture) = Picture::bind(doc, sheet, anchor, e, stream) else {
                continue;
            };
            result.pages.entry(anchor.page).or_default().push(picture);
            result.streams.insert(stream);
            result.frames.insert(id);
        }
        result
    }
}

impl Picture {
    fn bind(
        doc: &Document,
        sheet: &Sheet,
        a: &FrameAnchor,
        e: &ObjectEmbeddingFrameCandidate,
        stream: usize,
    ) -> Option<Self> {
        let frame = frame_at(doc, a.id)?;
        let (width, height) = (u32::from(frame.width()), u32::from(frame.height()));
        if read_be16_at(frame.raw_bytes(), 8)? != 1
            || (width, height) != (e.frame_width(), e.frame_height())
        {
            return None;
        }
        let [x, y, _, _] = sheet.frame_bounds(frame, a)?;
        let candidate = doc.object_stream_candidates().get(stream)?;
        let mut outer = candidate
            .image_payload_spans()
            .iter()
            .enumerate()
            .filter(|(_, s)| s.envelope().declared_payload_length().is_some());
        let (payload, span) = outer.next()?;
        let envelope = span.envelope();
        let header = envelope.header();
        if outer.next().is_some()
            || !span.complete()
            || span.dimensions().is_none()
            || envelope.header_start() != 0
            || !matches!(header, [4 | 9, 0, 1, 0, ..])
            || read_le32_at(header, 4)? != u32::from(e.primary_width())
            || read_le32_at(header, 8)? != u32::from(e.primary_height())
            || envelope.declared_payload_length()?.value() != span.len()
            || !matches!(span.mime(), "image/jpeg" | "image/png" | "image/gif")
            || span.mime() == "image/gif"
                && gif_payload_extent(span.payload()) != Some((span.len(), 1))
        {
            return None;
        }
        Some(Self {
            frame: a.id,
            embedding: e.embedding_index(),
            stream,
            payload,
            bbox: [x, y, width, height],
        })
    }

    #[cfg(feature = "bitmap-images")]
    fn uri(&self, doc: &Document) -> Option<String> {
        let span = doc
            .object_stream_candidates()
            .get(self.stream)?
            .image_payload_spans()
            .get(self.payload)?;
        Some(format!(
            "data:{};base64,{}",
            span.mime(),
            BASE64_STANDARD.encode(span.payload())
        ))
    }

    #[cfg(not(feature = "bitmap-images"))]
    fn uri(&self, _: &Document) -> Option<String> {
        None
    }
}

impl DocumentCore {
    pub(crate) fn recorded_picture_frame(&self, id: u16) -> bool {
        self.recorded_layout
            .as_ref()
            .is_some_and(|r| r.pictures.frames.contains(&id))
    }

    pub(crate) fn recorded_picture_stream(&self, stream: usize) -> bool {
        self.recorded_layout
            .as_ref()
            .is_some_and(|r| r.pictures.streams.contains(&stream))
    }

    fn pictures_on(&self, page: usize) -> &[Picture] {
        self.recorded_layout
            .as_ref()
            .and_then(|r| r.pictures.pages.get(&page))
            .map_or(&[], Vec::as_slice)
    }

    pub(crate) fn push_recorded_pictures_svg(&self, output: &mut String, page: usize) {
        for p in self.pictures_on(page) {
            let Some(uri) = p.uri(&self.document) else {
                continue;
            };
            let [x, y, w, h] = p.bbox.map(hundredth_millimeters_to_css_px);
            output.push_str(&format!(r#"<image class="rjtd-recorded-picture" data-frame-id="{}" data-embedding-index="{}" data-decoded="false" data-geometry-decoded="false" data-placement-proven="false" x="{x:.3}" y="{y:.3}" width="{w:.3}" height="{h:.3}" preserveAspectRatio="none" href="{uri}" xlink:href="{uri}"/>"#,p.frame,p.embedding));
        }
    }

    pub(crate) fn push_recorded_pictures_layer(&self, layers: &mut PageLayerOutput, page: usize) {
        for p in self.pictures_on(page) {
            let Some(uri) = p.uri(&self.document) else {
                continue;
            };
            layers.push(|out| {
                let [x, y, width, height] = p.bbox.map(hundredth_millimeters_to_css_px);
                out.push_str(&format!(r#"{{"type":"image","bbox":{{"x":{x:.3},"y":{y:.3},"width":{width:.3},"height":{height:.3}}},"dataUri":"{uri}","source":"DocumentText+Frame+EmbeddingInfo+Contents","frameId":{},"embeddingIndex":{},"objectCandidateIndex":{},"payloadIndex":{},"decoded":false,"geometryDecoded":false,"placementProven":false,"pageAssignmentDecoded":false}}"#,p.frame,p.embedding,p.stream,p.payload));
            });
        }
    }
}
