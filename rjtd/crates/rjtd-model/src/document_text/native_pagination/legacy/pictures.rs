//! Legacy picture ownership is independent of stream order. Resolve the
//! reference on a physical row through Frame and EmbeddingInfo to one
//! bounded Contents or DIB payload. Never follow an embedded external path.
mod art;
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
enum PictureSource {
    Art(art::Artwork),
    Contents(usize),
    Dib,
}

#[derive(Debug, Clone)]
struct Picture {
    frame: u16,
    embedding: usize,
    stream: usize,
    source: PictureSource,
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
        if anchors.is_empty() {
            return result;
        }
        let mut owners = BTreeMap::new();
        for a in anchors {
            owners
                .entry(a.id)
                .and_modify(|v| *v = None)
                .or_insert(Some(a));
        }
        // An object ID survives deletion of earlier frames. Join anchors
        // by unique ID, keeping record order for the separate style list.
        let mut by_id = BTreeMap::new();
        for (i, frame) in doc.object_frame_records().iter().enumerate() {
            if frame.row_index() != i || by_id.insert(frame.object_id(), frame).is_some() {
                return Self::default();
            }
        }
        let mut streams = BTreeMap::new();
        for (i, s) in doc.object_stream_candidates().iter().enumerate() {
            streams
                .entry(s.path())
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
        }
        let frames = || {
            doc.object_embedding_frames().iter().chain(
                doc.object_stream_candidates().iter().filter_map(|s| {
                    s.dib.as_ref().map(|d| &d.frame).or_else(|| {
                        s.embedded_press_snapshot_candidate()?
                            .zero_art_frame
                            .as_deref()
                    })
                }),
            )
        };
        let styles = art::frame_styles(doc);
        let mut refs = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for e in frames() {
            if !refs.insert(e.frame_ref()) || !ids.insert(e.embedding_index()) {
                return Self::default();
            }
        }
        for e in frames() {
            let leaf = match e.class_name() {
                "JS.PictureCtrl.1" => "Contents",
                "" | "JSFart.Art.2" => "\x03EmbeddedPress",
                _ => continue,
            };
            let Ok(id) = u16::try_from(e.frame_ref()) else {
                continue;
            };
            let Some(Some(anchor)) = owners.get(&id) else {
                continue;
            };
            let path = format!("/EmbedItems/Embedding {}/{leaf}", e.embedding_index());
            let Some(&Some(stream)) = streams.get(path.as_str()) else {
                continue;
            };
            if e.class_name() == "JSFart.Art.2" {
                let art = format!(
                    "/EmbedItems/Embedding {}/JSFart2Contents",
                    e.embedding_index()
                );
                let Some(&Some(index)) = streams.get(art.as_str()) else {
                    continue;
                };
                if !doc.object_stream_candidates()[index]
                    .jsfart_stream_profile_candidate()
                    .is_some_and(|s| {
                        s.magic_family() == "jsfart-object-utf16le" && s.magic_offset() == 0
                    })
                {
                    continue;
                }
            }
            let Some(&frame) = by_id.get(&id) else {
                continue;
            };
            let Some(picture) = Picture::bind(
                doc,
                sheet,
                anchor,
                frame,
                e,
                stream,
                styles.get(&id).copied(),
            ) else {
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
        frame: &ObjectFrameRecordCandidate,
        e: &ObjectEmbeddingFrameCandidate,
        stream: usize,
        style: Option<&[u8]>,
    ) -> Option<Self> {
        let frame = checked_frame(frame)?;
        let (width, height) = (e.frame_width(), e.frame_height());
        if read_be16_at(frame.raw_bytes(), 8)? != 1 || width == 0 || height == 0 {
            return None;
        }
        let [x, y, w, h] = sheet.frame_bounds(frame, a)?;
        if (w, h) != (width, height)
            && !(e.class_name() == "JSFart.Art.2"
                && width < w
                && height < h
                && frame.x() == 0
                && read_be16_at(frame.raw_bytes(), 16)? == 1
                && read_be16_at(frame.raw_bytes(), 22)? == 1
                && read_be16_at(frame.raw_bytes(), 54)? == 0x100
                && style?.get(68..88)?
                    == [0, 0, 0, 0, 0, 15, 1, 0, 0, 3, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0])
        {
            return None;
        }
        let candidate = doc.object_stream_candidates().get(stream)?;
        let source = if e.class_name().is_empty() {
            if &candidate.dib.as_ref()?.frame != e {
                return None;
            }
            PictureSource::Dib
        } else if e.class_name() == "JSFart.Art.2" {
            PictureSource::Art(art::Artwork::read(
                candidate.embedded_press_snapshot_candidate()?,
                e,
                art::decoration(style, a.id, [x, y, w, h]),
            )?)
        } else {
            PictureSource::Contents(Self::contents(candidate, e)?)
        };
        Some(Self {
            frame: a.id,
            embedding: e.embedding_index(),
            stream,
            source,
            bbox: [x, y, width, height],
        })
    }

    fn contents(
        candidate: &ObjectStreamCandidate,
        e: &ObjectEmbeddingFrameCandidate,
    ) -> Option<usize> {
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
        Some(payload)
    }

    #[cfg(feature = "bitmap-images")]
    fn uri(&self, doc: &Document) -> Option<String> {
        let candidate = doc.object_stream_candidates().get(self.stream)?;
        let index = match self.source {
            PictureSource::Art(_) => return None,
            PictureSource::Dib => return candidate.dib.as_ref()?.png_uri(),
            PictureSource::Contents(i) => i,
        };
        let span = candidate.image_payload_spans().get(index)?;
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
            if let PictureSource::Art(art) = &p.source {
                for rect in &art.decoration {
                    rect.push_svg(output);
                }
                art.paths(p, &self.document, |path| path.svg(output));
                continue;
            }
            let Some(uri) = p.uri(&self.document) else {
                continue;
            };
            let [x, y, w, h] = p.bbox.map(hundredth_millimeters_to_css_px);
            output.push_str(&format!(r#"<image class="rjtd-recorded-picture" data-frame-id="{}" data-embedding-index="{}" data-decoded="false" data-geometry-decoded="false" data-placement-proven="false" x="{x:.3}" y="{y:.3}" width="{w:.3}" height="{h:.3}" preserveAspectRatio="none" href="{uri}" xlink:href="{uri}"/>"#,p.frame,p.embedding));
        }
    }

    pub(crate) fn push_recorded_pictures_layer(&self, layers: &mut PageLayerOutput, page: usize) {
        for p in self.pictures_on(page) {
            let (source, payload) = match &p.source {
                PictureSource::Art(art) => {
                    for rect in &art.decoration {
                        layers.push(|out| rect.push_layer(out, "/EmbedFrame"));
                    }
                    art.paths(p, &self.document, |path| layers.push(|out| path.layer(out)));
                    continue;
                }
                PictureSource::Contents(i) => ("Contents", i.to_string()),
                PictureSource::Dib => ("EmbeddedPress+DIB", "null".to_owned()),
            };
            let Some(uri) = p.uri(&self.document) else {
                continue;
            };
            layers.push(|out| {
                let [x, y, width, height] = p.bbox.map(hundredth_millimeters_to_css_px);
                out.push_str(&format!(r#"{{"type":"image","bbox":{{"x":{x:.3},"y":{y:.3},"width":{width:.3},"height":{height:.3}}},"dataUri":"{uri}","source":"DocumentText+Frame+EmbeddingInfo+{source}","frameId":{},"embeddingIndex":{},"objectCandidateIndex":{},"payloadIndex":{payload},"decoded":false,"geometryDecoded":false,"placementProven":false,"pageAssignmentDecoded":false}}"#,p.frame,p.embedding,p.stream));
            });
        }
    }
}
