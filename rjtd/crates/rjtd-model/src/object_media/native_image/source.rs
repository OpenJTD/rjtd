use crate::{
    Document, DocumentTextFlowKind, ObjectImageDeclaredLengthCandidate, TextSourceSpan,
    document_text_raw_stream, read_be16_at,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeImageMode {
    Inline,
    Wrap,
    Front,
}

impl NativeImageMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inline => "inline",
            Self::Wrap => "wrap",
            Self::Front => "front",
        }
    }
}

/// Single-slot PNG/frame association in the controlled horizontal profile.
/// Other associations and alignment fields retain raw/candidate status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentImageFrameCandidate {
    pub(super) mode: NativeImageMode,
    pub(super) record_span: TextSourceSpan,
    pub(super) cache_end: usize,
    pub(super) image_index: usize,
    pub(super) payload_index: usize,
    pub(super) x: u16,
    pub(super) y: u16,
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) wrap_margin: u16,
}

impl DocumentImageFrameCandidate {
    pub fn mode(&self) -> NativeImageMode {
        self.mode
    }
    pub fn record_span(&self) -> &TextSourceSpan {
        &self.record_span
    }
    pub fn cache_end_unit(&self) -> usize {
        self.cache_end
    }
    pub fn image_index(&self) -> usize {
        self.image_index
    }
    pub fn payload_index(&self) -> usize {
        self.payload_index
    }
    pub fn geometry_mm100(&self) -> [u16; 4] {
        [self.x, self.y, self.width, self.height]
    }
    pub fn wrap_margin_mm100(&self) -> u16 {
        self.wrap_margin
    }
}

impl Document {
    pub fn image_frame_candidates(&self) -> Vec<DocumentImageFrameCandidate> {
        if self.object_frame_records().is_empty() {
            return Vec::new();
        }
        if let Some(frame) = native_image_binding(self) {
            return vec![frame];
        }
        matched_picture_frames(self).unwrap_or_default()
    }
}

pub(super) fn native_image_binding(document: &Document) -> Option<DocumentImageFrameCandidate> {
    if !document.object_embedding_frames().is_empty()
        || document.object_stream_candidates().iter().any(|c| {
            !c.fdm_raw_vector_commands().is_empty()
                || c.jseq3_formula_candidate().is_some()
                || c.embedded_press_snapshot_candidate().is_some()
        })
    {
        return None;
    }
    let frames = document
        .object_stream_candidates()
        .iter()
        .filter(|c| c.path() == "/Frame")
        .collect::<Vec<_>>();
    let [source] = frames.as_slice() else {
        return None;
    };
    if source.size() != 76
        || source.payload_prefix() != [0, 1, 0, 4, 0, 2, 0, 1, 1, 1, 0, 4, 0, 0, 0, 1]
    {
        return None;
    }
    let [frame] = document.object_frame_records() else {
        return None;
    };
    if frame.source_path() != "/Frame"
        || frame.row_index() != 0
        || frame.row_start() != 16
        || frame.object_id() != 0
        || frame.object_type() != 1
    {
        return None;
    }
    let bytes = frame.raw_bytes();
    let profile = [
        0x102_u16, 56, 0, 0, 1, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 200, 1, 0, 0, 4,
        0x304, 0, 0,
    ];
    if bytes.len() != 60
        || bytes
            .as_chunks::<2>()
            .0
            .iter()
            .zip(profile)
            .enumerate()
            .any(|(i, (word, expected))| {
                !matches!(i, 8 | 14 | 16 | 18 | 20 | 23) && u16::from_be_bytes(*word) != expected
            })
    {
        return None;
    }
    let mode = match (read_be16_at(bytes, 16)?, read_be16_at(bytes, 46)?) {
        (0, 1) => NativeImageMode::Inline,
        (1, 1) => NativeImageMode::Wrap,
        (1, 4) => NativeImageMode::Front,
        _ => return None,
    };
    let images = document
        .object_stream_candidates()
        .iter()
        .enumerate()
        .flat_map(|(index, c)| {
            c.image_payload_spans()
                .iter()
                .enumerate()
                .map(move |(payload, span)| (index, payload, c, span))
        })
        .collect::<Vec<_>>();
    let [(image_index, payload_index, image, span)] = images.as_slice() else {
        return None;
    };
    if image.path() != "/EmbedItems/Embedding 1/Contents"
        || !span.complete()
        || span.mime() != "image/png"
        || span
            .envelope()
            .declared_payload_length()
            .map(ObjectImageDeclaredLengthCandidate::value)
            != Some(span.len())
    {
        return None;
    }
    let size = span.dimensions()?;
    if size.width() == 0 || size.height() == 0 {
        return None;
    }
    if frame.width() == 0
        || frame.height() == 0
        || frame.y() != 0
        || u64::from(frame.width()) * u64::from(size.height())
            != u64::from(frame.height()) * u64::from(size.width())
    {
        return None;
    }
    let flow = document.document_text_flow()?;
    let records = flow
        .events()
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind() == DocumentTextFlowKind::Record)
        .collect::<Vec<_>>();
    let [(index, record)] = records.as_slice() else {
        return None;
    };
    let context = if mode == NativeImageMode::Inline {
        (0x107, 0x10)
    } else {
        (0x507, 0x12)
    };
    if record.raw_words()
        != [
            0x1c, 0, 14, 0, 0x30, 0xffff, context.0, context.1, 0, 0, 14, 0, 0, 0x1f,
        ]
    {
        return None;
    }
    let group = flow.events().get(index + 1..index + 5)?;
    let [start, prefix, value, suffix] = group else {
        return None;
    };
    if start.kind() != DocumentTextFlowKind::Control
        || start.code() != Some(0x1c)
        || prefix.kind() != DocumentTextFlowKind::Opaque
        || prefix.raw_words() != [1, 7, 0, 0, 1]
        || value.kind() != DocumentTextFlowKind::Inline
        || value.selector() != Some(1)
        || !value.text().is_empty()
        || value.unit_end().checked_sub(value.unit_start())? != 3
        || suffix.kind() != DocumentTextFlowKind::Opaque
        || suffix.raw_words() != [5, 0, 1, 0x1f]
        || record.unit_end() != start.unit_start()
        || !group
            .windows(2)
            .all(|pair| pair[0].unit_end() == pair[1].unit_start())
    {
        return None;
    }
    let raw = document_text_raw_stream(document)?;
    if raw.get(value.source_span().byte_start()..value.source_span().byte_end())?
        != [0, 0x1d, 0, 2, 0, 0x1e]
    {
        return None;
    }
    let text_events = flow
        .events()
        .iter()
        .filter(|e| e.kind() == DocumentTextFlowKind::Text)
        .collect::<Vec<_>>();
    if flow.events().len()
        != if mode == NativeImageMode::Inline {
            7
        } else {
            6
        }
        || text_events.len()
            != if mode == NativeImageMode::Inline {
                2
            } else {
                1
            }
        || text_events.iter().any(|e| {
            e.text().is_empty()
                || e.text().encode_utf16().count() > 256
                || e.text().chars().any(char::is_control)
        })
    {
        return None;
    }
    if mode == NativeImageMode::Inline {
        if text_events[0].unit_start() != flow.source_span().unit_start()
            || text_events[0].unit_end() != record.unit_start()
            || text_events[1].unit_start() != suffix.unit_end()
        {
            return None;
        }
    } else if record.unit_start() != flow.source_span().unit_start()
        || text_events[0].unit_start() != suffix.unit_end()
    {
        return None;
    }
    Some(DocumentImageFrameCandidate {
        mode,
        record_span: record.source_span().clone(),
        cache_end: suffix.unit_end(),
        image_index: *image_index,
        payload_index: *payload_index,
        x: frame.x(),
        y: frame.y(),
        width: frame.width(),
        height: frame.height(),
        wrap_margin: 200,
    })
}

// The writer's expanded association is deliberately separate from the
// single-line rendering heuristic. Check the frame, reference, complete image,
// and paired placeholder for every slot, including empty image-only rows.
fn matched_picture_frames(document: &Document) -> Option<Vec<DocumentImageFrameCandidate>> {
    let frames = document.object_frame_records();
    let n = frames.len();
    if !(1..=256).contains(&n) {
        return None;
    }
    let objects = document.object_stream_candidates();
    let mut sources = objects.iter().filter(|c| c.path() == "/Frame");
    let source = sources.next()?;
    let mut prefix = [0, 1, 0, 4, 0, 2, 0, 1, 1, 1, 0, 4, 0, 0, 0, 0];
    prefix[14..].copy_from_slice(&(n as u16).to_be_bytes());
    if sources.next().is_some()
        || source.size() != 16 + n * 60
        || source.payload_prefix() != prefix
        || objects
            .iter()
            .map(|o| o.image_payload_spans().len())
            .sum::<usize>()
            != n
    {
        return None;
    }
    let flow = document.document_text_flow()?;
    let raw = document_text_raw_stream(document)?;
    let mut ids = std::collections::BTreeSet::new();
    let mut result = Vec::new();
    for (i, record) in flow.events().iter().enumerate() {
        if record.kind() != DocumentTextFlowKind::Record
            || record.record_class() != Some(0)
            || record.raw_words().get(4) != Some(&0x30)
        {
            continue;
        }
        let id = *record.raw_words().get(8)?;
        if !ids.insert(id) {
            return None;
        }
        let f = frames.get(id as usize)?;
        if f.source_path() != "/Frame"
            || f.row_index() != usize::from(id)
            || f.object_id() != id
            || f.object_type() != 1
        {
            return None;
        }
        let row = f.raw_bytes();
        let word = |i: usize| read_be16_at(row, i * 2);
        let mode = match (word(8)?, word(23)?) {
            (0, 1) => NativeImageMode::Inline,
            (1, 1) => NativeImageMode::Wrap,
            (1, 4) => NativeImageMode::Front,
            _ => return None,
        };
        let (kind, context) = if mode == NativeImageMode::Inline {
            (0x107, 0x10)
        } else {
            (0x507, 0x12)
        };
        if record.raw_words()
            != [
                28, 0, 14, 0, 0x30, 0xffff, kind, context, id, 0, 14, 0, 0, 31,
            ]
        {
            return None;
        }
        let prefix = record.source_span().byte_end();
        let placeholder = [28u16, 1, 7, 0, 0, 1, 29, 2, 30, 5, 0, 1, 31];
        if !raw
            .get(prefix..prefix + 26)?
            .iter()
            .copied()
            .eq(placeholder.into_iter().flat_map(u16::to_be_bytes))
        {
            return None;
        }
        let group = flow.events().get(i + 1..i + 5)?;
        if group[0].unit_start() != record.unit_end()
            || group[3].unit_end() != record.unit_end() + 13
            || group[2].kind() != DocumentTextFlowKind::Inline
            || !group[2].text().is_empty()
        {
            return None;
        }
        let path = format!("/EmbedItems/Embedding {}/Contents", usize::from(id) + 1);
        let mut found = objects.iter().enumerate().filter(|(_, o)| o.path() == path);
        let (index, object) = found.next()?;
        let [span] = object.image_payload_spans() else {
            return None;
        };
        if found.next().is_some()
            || !span.complete()
            || !matches!(span.mime(), "image/png" | "image/jpeg")
            || span.envelope().declared_payload_length().is_none_or(|len| {
                len.endian() != "le32"
                    || len.offset() + 4 != span.start()
                    || len.value() != span.len()
            })
        {
            return None;
        }
        let dimensions = span.dimensions()?;
        let (x, y, w, h, gap) = (f.x(), f.y(), f.width(), f.height(), word(22)?);
        if row.len() != 60
            || w == 0
            || h == 0
            || dimensions.width() == 0
            || dimensions.height() == 0
            || gap > 6000
        {
            return None;
        }
        let height = (u64::from(w) * u64::from(dimensions.height())
            + u64::from(dimensions.width()) / 2)
            / u64::from(dimensions.width());
        if height.max(1) != u64::from(h) {
            return None;
        }
        let expected = [
            0x102,
            56,
            0,
            id,
            1,
            0,
            1,
            0,
            word(8)?,
            1,
            0,
            0,
            0,
            0,
            x,
            0,
            y,
            0,
            w,
            0,
            h,
            0,
            gap,
            word(23)?,
            0,
            0,
            4,
            0x304,
            0,
            0,
        ];
        if !row
            .iter()
            .copied()
            .eq(expected.into_iter().flat_map(u16::to_be_bytes))
        {
            return None;
        }
        result.push(DocumentImageFrameCandidate {
            mode,
            record_span: record.source_span().clone(),
            cache_end: group[3].unit_end(),
            image_index: index,
            payload_index: 0,
            x,
            y,
            width: w,
            height: h,
            wrap_margin: gap,
        });
    }
    (result.len() == n).then_some(result)
}
