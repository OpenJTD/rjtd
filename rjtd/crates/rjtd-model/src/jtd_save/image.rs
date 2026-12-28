use super::*;
use crate::block_text_model::{png_payload_dimensions, png_payload_end};
use rjtd_core::ParseLimits;

impl Document {
    /// Replace one recognized PNG without changing its pixel dimensions,
    /// frame, wrap mode or source path. Other embeddings remain unsupported.
    /// This does not apply unrelated changes to the in-memory document.
    pub fn prepare_original_png_replacement(
        &self,
        expected: &[u8],
        replacement: &[u8],
        max_output_bytes: usize,
    ) -> Result<Vec<u8>> {
        let unsupported =
            || Error::Unsupported("expected a single bound JTD PNG and unchanged frame dimensions");
        let [source] = self.source_containers() else {
            return Err(unsupported());
        };
        check_size(source.bytes(), max_output_bytes)?;
        check_size(replacement, max_output_bytes)?;
        let frames = self.image_frame_candidates();
        let [frame] = frames.as_slice() else {
            return Err(unsupported());
        };
        let object = &self.object_stream_candidates()[frame.image_index()];
        let span = &object.image_payload_spans()[frame.payload_index()];
        let length = span
            .envelope()
            .declared_payload_length()
            .ok_or_else(unsupported)?;
        let dimensions = png_payload_dimensions(replacement).ok_or_else(unsupported)?;
        if length.endian() != "le32"
            || length.offset().checked_add(4) != Some(span.start())
            || span.payload() != expected
            || span.dimensions() != Some(dimensions)
            || png_payload_end(replacement, 0) != Some(replacement.len())
        {
            return Err(unsupported());
        }
        let mut budget = ParseLimits::DEFAULT.resource_budget();
        budget.reserve_image(replacement.len())?;
        budget.check_image_dimensions(dimensions.width(), dimensions.height())?;
        // The stream inventory recognizes a signature and IEND, not whether
        // the pixel data actually decodes. Verify it before publishing.
        ::image::load_from_memory(replacement)
            .map_err(|_| Error::InvalidData("undecodable replacement PNG".into()))?;
        let entries = source.directory_entries()?;
        let directory_id = stream_id(&entries, object.path())?.ok_or_else(unsupported)?;
        let mut content = read(source, directory_id, max_output_bytes)?;
        if content.get(span.start()..span.end()) != Some(expected) {
            return Err(unsupported());
        }
        if expected == replacement {
            return Ok(source.bytes().to_vec());
        }
        let len = content
            .len()
            .checked_sub(expected.len())
            .and_then(|n| n.checked_add(replacement.len()))
            .ok_or_else(unsupported)?;
        if len > max_output_bytes {
            return Err(Error::ResourceLimit {
                resource: "JTD picture stream bytes",
                limit: max_output_bytes,
                actual: len,
            });
        }
        let size = u32::try_from(replacement.len()).map_err(|_| unsupported())?;
        let old = content.clone();
        content[length.offset()..span.start()].copy_from_slice(&size.to_le_bytes());
        content.splice(span.start()..span.end(), replacement.iter().copied());
        let bytes = rewrite_cfb_streams_with_limit(
            source.bytes(),
            &[CfbStreamReplacement {
                directory_id,
                expected: &old,
                replacement: &content,
            }],
            max_output_bytes,
        )?;
        let after = parse_document(&bytes)?;
        if after.image_frame_candidates() != frames
            || after.object_stream_candidates()[frame.image_index()].image_payload_spans()
                [frame.payload_index()]
            .payload()
                != replacement
            || after.document_text_flow() != self.document_text_flow()
        {
            return Err(Error::InvalidData(
                "JTD picture or frame changed on reopening".into(),
            ));
        }
        Ok(bytes)
    }
}

use crate::NativeImageMode;
use rjtd_core::document_text::{JtdPictureMarker, rewrite_picture_markers};

/// Insert a picture before an original body unit or resize the picture
/// already anchored there. Pass the original payload for a frame-only edit.
/// Width and offsets use hundredths of a millimetre, height follows aspect.
#[derive(Debug, Clone, Copy)]
pub struct JtdPicture<'a> {
    pub unit_start: usize,
    pub data: &'a [u8],
    pub mode: NativeImageMode,
    pub offset: [u16; 2],
    pub width: u16,
    pub gap: u16,
}

const FRAME: &str = "/Frame";
const INFO: &str = "/EmbedItems/EmbeddingInfo";
fn invalid_picture() -> Error {
    Error::Unsupported("unrecognized JTD picture or frame layout")
}
fn store_le(dst: &mut [u8], at: usize, value: u32) {
    dst[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

impl JtdPicture<'_> {
    fn validate(self, budget: &mut rjtd_core::ResourceBudget) -> Result<([u32; 2], u16)> {
        if self.width == 0 || self.gap > 6000 {
            return Err(invalid_picture());
        }
        budget.reserve_image(self.data.len())?;
        let format = ::image::guess_format(self.data).map_err(|_| invalid_picture())?;
        match format {
            ::image::ImageFormat::Png if png_payload_end(self.data, 0) == Some(self.data.len()) => {
            }
            ::image::ImageFormat::Jpeg if self.data.ends_with(&[255, 217]) => {}
            _ => return Err(invalid_picture()),
        }
        let (w, h) = ::image::ImageReader::with_format(std::io::Cursor::new(self.data), format)
            .into_dimensions()
            .map_err(|_| invalid_picture())?;
        if w == 0 || h == 0 {
            return Err(invalid_picture());
        }
        budget.check_image_dimensions(w, h)?;
        ::image::load_from_memory_with_format(self.data, format).map_err(|_| invalid_picture())?;
        let height = (u64::from(self.width) * u64::from(h) + u64::from(w) / 2) / u64::from(w);
        let height = u16::try_from(height.max(1)).map_err(|_| invalid_picture())?;
        Ok((
            [w, h].map(|v| ((u64::from(v) * 2540 + 48) / 96) as u32),
            height,
        ))
    }

    fn frame(self, id: u16, height: u16) -> Vec<u8> {
        let [x, y] = self.offset;
        let (floating, layer) = match self.mode {
            NativeImageMode::Inline => (0, 1),
            NativeImageMode::Wrap => (1, 1),
            NativeImageMode::Front => (1, 4),
        };
        [
            0x102, 56, 0, id, 1, 0, 1, 0, floating, 1, 0, 0, 0, 0, x, 0, y, 0, self.width, 0,
            height, 0, self.gap, layer, 0, 0, 4, 0x304, 0, 0,
        ]
        .into_iter()
        .flat_map(u16::to_be_bytes)
        .collect()
    }

    fn contents(self, [w, h]: [u32; 2]) -> Result<Vec<u8>> {
        // Length-prefixed embedded bytes. Keep the source pathname empty.
        let mut data = vec![0; 46];
        data[..4].copy_from_slice(&[9, 0, 1, 0]);
        store_le(&mut data, 4, w);
        store_le(&mut data, 8, h);
        data[18] = 1;
        data[24] = 1;
        store_le(&mut data, 25, w);
        store_le(&mut data, 29, h);
        store_le(
            &mut data,
            42,
            u32::try_from(self.data.len()).map_err(|_| invalid_picture())?,
        );
        data.extend(self.data);
        let mut tail = [0u8; 44];
        tail[33] = 1;
        tail[38..40].fill(255);
        data.extend(tail);
        Ok(data)
    }

    fn info(self, id: u16, [w, h]: [u32; 2], height: u16) -> [u8; 160] {
        let mut row = [0; 160];
        row[1] = 1;
        row[4] = 2;
        store_le(&mut row, 8, u32::from(id) + 1);
        store_le(&mut row, 14, w);
        store_le(&mut row, 18, h);
        row[22] = 25;
        row[30] = 1;
        row[34..38].fill(255);
        row[38] = 1;
        let class = "JS.PictureCtrl.1\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        store_le(&mut row, 42, class.len() as u32);
        row[46..80].copy_from_slice(&class);
        store_le(&mut row, 80, u32::from(id));
        store_le(&mut row, 84, u32::from(self.width));
        store_le(&mut row, 88, u32::from(height));
        row[116] = 1;
        row[130] = 2;
        row
    }
}

impl Document {
    /// Apply the complete list in source order. Declare every existing image
    /// explicitly so the operation can never orphan an opaque embedding.
    pub fn prepare_original_pictures(
        &self,
        pictures: &[JtdPicture<'_>],
        limit: usize,
    ) -> Result<Vec<u8>> {
        if pictures.is_empty() || pictures.len() > 256 {
            return Err(invalid_picture());
        }
        let source = self.writable_source()?;
        check_size(source.bytes(), limit)?;
        let entries = source.directory_entries()?;
        let get = |path| {
            stream_id(&entries, path)?
                .map(|id| read(source, id, limit))
                .transpose()
        };
        let mut old = self.image_frame_candidates().into_iter().peekable();
        let count = old.len();
        if count > pictures.len() || stream_id(&entries, "/FootnoteLink")?.is_some() {
            return Err(invalid_picture());
        }
        let n = pictures.len();
        let header = [1u16, 4, 2, 1, 0x101, 4, 0, n as u16];
        let mut frames = header
            .into_iter()
            .flat_map(u16::to_be_bytes)
            .collect::<Vec<_>>();
        frames.resize(16 + 60 * n, 0);
        let mut info = match (get(FRAME)?, get(INFO)?) {
            (None, None)
                if count == 0
                    && !entries
                        .iter()
                        .any(|e| e.path().is_some_and(|p| p.starts_with("/EmbedItems/"))) =>
            {
                vec![0; 16]
            }
            (Some(f), Some(info))
                if count > 0
                    && f.len() == 16 + 60 * count
                    && info.len() == 16 + 160 * count
                    && info[..4] == (count as u32).to_le_bytes() =>
            {
                info
            }
            _ => return Err(invalid_picture()),
        };
        store_le(&mut info, 0, n as u32);
        info.resize(16 + 160 * n, 0);
        let original = get(DOCUMENT_TEXT_PATH)?.ok_or_else(invalid_picture)?;
        let mut budget = ParseLimits::DEFAULT.resource_budget();
        let mut changes = Vec::new();
        let mut markers = Vec::new();
        let mut next = count;
        let mut size = 0usize;
        for &pic in pictures {
            size = size.saturating_add(pic.data.len());
            if size > limit {
                return Err(invalid_picture());
            }
            let (physical, height) = pic.validate(&mut budget)?;
            let existing = old.next_if(|f| f.record_span().unit_start() == pic.unit_start);
            let (id, previous_floating) = if let Some(f) = existing {
                let object = &self.object_stream_candidates()[f.image_index()];
                if object.image_payload_spans()[f.payload_index()].payload() != pic.data {
                    return Err(invalid_picture());
                }
                let id = object
                    .path()
                    .strip_prefix("/EmbedItems/Embedding ")
                    .and_then(|v| v.strip_suffix("/Contents"))
                    .and_then(|v| v.parse::<usize>().ok())
                    .and_then(|v| v.checked_sub(1))
                    .filter(|v| *v < count)
                    .ok_or_else(invalid_picture)?;
                (id, Some(f.mode() != NativeImageMode::Inline))
            } else {
                let id = next;
                next += 1;
                if id >= n {
                    return Err(invalid_picture());
                }
                changes.push((
                    format!("/EmbedItems/Embedding {}/Contents", id + 1),
                    pic.contents(physical)?,
                ));
                (id, None)
            };
            markers.push(JtdPictureMarker {
                unit_start: pic.unit_start,
                id: id as u16,
                previous_floating,
                floating: pic.mode != NativeImageMode::Inline,
            });
            let start = 16 + 60 * id;
            frames[start..start + 60].copy_from_slice(&pic.frame(id as u16, height));
            let row = &mut info[16 + 160 * id..16 + 160 * (id + 1)];
            let template = pic.info(id as u16, physical, height);
            if id < count {
                if row[..12] != template[..12] || row[42..84] != template[42..84] {
                    return Err(invalid_picture());
                }
                row[84..92].copy_from_slice(&template[84..92]);
            } else {
                row.copy_from_slice(&template);
            }
        }
        if old.next().is_some() {
            return Err(invalid_picture());
        }
        let body = rewrite_picture_markers(&original, &markers, limit)?;
        if let Some(lines) = get("/LineMark")? {
            let pages = get("/PageMark")?;
            let rebased = body.rebase_line_mark_with_pages(&lines, pages.as_deref(), limit)?;
            changes.push(("/LineMark".into(), rebased));
        }
        changes.extend([
            (DOCUMENT_TEXT_PATH.into(), body.into_bytes()),
            (FRAME.into(), frames),
            (INFO.into(), info),
        ]);
        let bytes = self.related_streams(&changes, limit)?;
        let check = parse_document(&bytes)?;
        let result = check.image_frame_candidates();
        if result.len() != pictures.len()
            || rjtd_core::document_text::extract_document_text(&original)
                != rjtd_core::document_text::extract_document_text(
                    crate::document_text_raw_stream(&check).ok_or_else(invalid_picture)?,
                )
            || result.iter().zip(pictures).any(|(f, p)| {
                let [x, y, w, _] = f.geometry_mm100();
                f.mode() != p.mode
                    || p.offset != [x, y]
                    || p.width != w
                    || f.wrap_margin_mm100() != p.gap
                    || check.object_stream_candidates()[f.image_index()].image_payload_spans()
                        [f.payload_index()]
                    .payload()
                        != p.data
            })
        {
            return Err(Error::InvalidData(
                "JTD picture association did not round trip".into(),
            ));
        }
        Ok(bytes)
    }
}
