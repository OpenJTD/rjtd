//! A placeable metafile in a picture control can have a pixel preview in
//! a separate GCI stream. Never execute the metafile or open its source path.
use crate::*;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PicturePreview {
    width: u32,
    height: u32,
    stride: usize,
    bgr: Arc<[u8]>,
}

impl PicturePreview {
    pub(crate) fn attach(
        candidates: &mut [ObjectStreamCandidate],
        streams: &[(String, Vec<u8>)],
        budget: &mut ResourceBudget,
    ) -> Result<()> {
        // The container pass visits the distinct paths in sorted order.
        let get = |path: &str| {
            streams
                .binary_search_by(|(p, _)| p.as_str().cmp(path))
                .ok()
                .map(|index| streams[index].1.as_slice())
        };
        for c in candidates {
            let Some(folder) = c.path().strip_suffix("/\x03EmbeddedPress") else {
                continue;
            };
            let Some(contents) = get(&format!("{folder}/Contents")) else {
                continue;
            };
            let Some(extent) = metafile_extent(contents) else {
                continue;
            };
            let Some(bytes) = get(c.path()) else { continue };
            let Some(snapshot) = &mut c.embedded_press_snapshot_candidate else {
                continue;
            };
            if (snapshot.width(), snapshot.height()) != extent {
                continue;
            }
            let Some((width, height, stride, pixels)) = bitmap(bytes, extent) else {
                continue;
            };
            budget.check_image_dimensions(width, height)?;
            budget.reserve_image(pixels.len())?;
            snapshot.picture_preview = Some(Self {
                width,
                height,
                stride,
                bgr: pixels.into(),
            });
        }
        Ok(())
    }

    pub(crate) fn png_uri(&self) -> Option<String> {
        let bitmap = image::RgbImage::from_fn(self.width, self.height, |x, y| {
            let i = y as usize * self.stride + x as usize * 3;
            image::Rgb([self.bgr[i + 2], self.bgr[i + 1], self.bgr[i]])
        });
        let mut png = std::io::Cursor::new(Vec::new());
        bitmap.write_to(&mut png, image::ImageFormat::Png).ok()?;
        Some(format!(
            "data:image/png;base64,{}",
            BASE64_STANDARD.encode(png.into_inner())
        ))
    }
}

fn metafile_extent(c: &[u8]) -> Option<(u32, u32)> {
    let start = 42 + usize::from(*c.get(16)?);
    let end = start.checked_add(read_le32_at(c, start - 4)? as usize)?;
    let data = c.get(start..end)?;
    if !c.starts_with(&[9, 0, 1, 0])
        || !data.starts_with(&[0xd7, 0xcd, 0xc6, 0x9a])
        || data.len() < 46
        || data[22..28] != [1, 0, 9, 0, 0, 3]
        || !data.ends_with(&[3, 0, 0, 0, 0, 0])
        || c.get(end..)?.len() != 48
        || c[end..end + 36].iter().any(|&b| b != 0)
        || c[end + 36..] != [0, 1, 0, 0, 0, 0, 255, 255, 0, 0, 0, 0]
        || (read_le32_at(data, 28)? as usize)
            .checked_mul(2)?
            .checked_add(22)?
            != data.len()
    {
        return None;
    }
    Some((read_le32_at(c, start - 17)?, read_le32_at(c, start - 13)?))
}

fn bitmap(bytes: &[u8], (w, h): (u32, u32)) -> Option<(u32, u32, usize, &[u8])> {
    let word = |i| read_le32_at(bytes, i);
    let width = word(172)?;
    let height = word(176)?;
    let stride = (width as usize)
        .checked_mul(3)?
        .checked_next_multiple_of(4)?;
    let pixels = bytes.get(220..)?;
    if !bytes.starts_with(b"JSSnapShot32\0")
        || bytes.get(44..48)? != b"GCI\0"
        || word(36)? as usize != bytes.len() - 32
        || word(56)? != 1
        || word(60)? as usize != bytes.len() - 128
        || word(128)? != word(60)?
        || word(132)? != 199
        || (word(144)?, word(148)?) != (w, h)
        || word(152)? as usize != bytes.len() - 156
        || word(156)? != 1
        || word(160)? != 0x800300
        || word(164)? != 0
        || word(168)? != 0
        || width == 0
        || height == 0
        || stride != word(180)? as usize
        || word(184)? != 0
        || word(188)? != 24
        || word(204)? != 64
        || stride.checked_mul(height as usize)? != pixels.len()
    {
        return None;
    }
    Some((width, height, stride, pixels))
}

#[test]
fn recorded_gci_preview_checks_extents_stride_and_payload_before_conversion() {
    let mut bytes = vec![0; 228];
    bytes[..13].copy_from_slice(b"JSSnapShot32\0");
    bytes[44..48].copy_from_slice(b"GCI\0");
    for (at, v) in [
        (36, 196u32),
        (56, 1),
        (60, 100),
        (128, 100),
        (132, 199),
        (144, 24),
        (148, 16),
        (152, 72),
        (156, 1),
        (160, 0x800300),
        (172, 2),
        (176, 1),
        (180, 8),
        (188, 24),
        (204, 64),
    ] {
        bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    bytes[220..].copy_from_slice(&[1, 2, 3, 4, 5, 6, 0, 0]);
    assert_eq!(bitmap(&bytes, (24, 16)), Some((2, 1, 8, &bytes[220..])));
    assert!(bitmap(&bytes, (16, 24)).is_none());
    assert!(bitmap(&bytes[..227], (24, 16)).is_none());
    for at in [36, 44, 60, 128, 132, 152, 160, 172, 176, 180, 188, 204] {
        let mut bad = bytes.clone();
        bad[at] ^= 2;
        assert!(bitmap(&bad, (24, 16)).is_none(), "offset {at}");
    }
}

#[test]
fn recorded_preview_requires_a_complete_placeable_metafile() {
    let mut b = [0u8; 136];
    b[..4].copy_from_slice(&[9, 0, 1, 0]);
    b[25] = 24;
    b[29] = 16;
    b[38] = 46;
    b[42..46].copy_from_slice(&[0xd7, 0xcd, 0xc6, 0x9a]);
    b[64..70].copy_from_slice(&[1, 0, 9, 0, 0, 3]);
    b[70] = 12;
    b[82] = 3;
    b[124..].copy_from_slice(&[0, 1, 0, 0, 0, 0, 255, 255, 0, 0, 0, 0]);
    assert_eq!(metafile_extent(&b), Some((24, 16)));
    for i in 0..b.len() {
        assert!(metafile_extent(&b[..i]).is_none());
    }
    for i in [42, 64, 70, 82, 97, 117, 125, 135] {
        let mut bad = b;
        bad[i] ^= 1;
        assert!(metafile_extent(&bad).is_none(), "offset {i}");
    }
}
