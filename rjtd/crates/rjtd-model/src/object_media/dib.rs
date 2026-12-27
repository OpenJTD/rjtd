//! A classless type-3 embedding can carry a complete bottom-up DIB instead
//! of a named picture control. Keep its frame out of the named-class list.
use crate::*;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EmbeddedDib {
    pub(crate) frame: ObjectEmbeddingFrameCandidate,
    width: u32,
    height: u32,
    pixels: Arc<[u8]>,
}

impl EmbeddedDib {
    pub(crate) fn parse(
        frame: ObjectEmbeddingFrameCandidate,
        bytes: &[u8],
        budget: &mut ResourceBudget,
    ) -> Result<Option<Self>> {
        let Some((width, height, pixels)) = bitmap(bytes) else {
            return Ok(None);
        };
        // The type-3 primary extents match the 96 dpi pixel dimensions
        // before the picture was resized on the page.
        let extent = |n: u32| (u64::from(n) * 2540 + 48) / 96;
        if extent(width) != u64::from(frame.primary_width())
            || extent(height) != u64::from(frame.primary_height())
        {
            return Ok(None);
        }
        budget.check_image_dimensions(width, height)?;
        budget.reserve_image(pixels.len())?;
        Ok(Some(Self {
            frame,
            width,
            height,
            pixels: pixels.into(),
        }))
    }

    #[cfg(feature = "bitmap-images")]
    pub(crate) fn png_uri(&self) -> Option<String> {
        let bitmap = image::RgbImage::from_fn(self.width, self.height, |x, y| {
            let index = ((self.height - 1 - y) as usize * self.width as usize + x as usize) * 4;
            image::Rgb([
                self.pixels[index + 2],
                self.pixels[index + 1],
                self.pixels[index],
            ])
        });
        let mut png = std::io::Cursor::new(Vec::new());
        bitmap.write_to(&mut png, image::ImageFormat::Png).ok()?;
        Some(format!(
            "data:image/png;base64,{}",
            BASE64_STANDARD.encode(png.into_inner())
        ))
    }
}

fn bitmap(bytes: &[u8]) -> Option<(u32, u32, &[u8])> {
    let dib = bytes.get(32..)?;
    let width = read_le32_at(dib, 4)?;
    let height = read_le32_at(dib, 8)?;
    if !bytes.starts_with(b"DIB\0")
        || bytes.get(28..32)? != [0, 0, 20, 0]
        || read_le32_at(dib, 0)? != 40
        || width == 0
        || height == 0
        || dib.get(12..20)? != [1, 0, 32, 0, 0, 0, 0, 0]
        || dib.get(24..40)? != [0; 16]
    {
        return None;
    }
    let size = width.checked_mul(height)?.checked_mul(4)?;
    if read_le32_at(dib, 20)? != size {
        return None;
    }
    let end = 40usize.checked_add(usize::try_from(size).ok()?)?;
    let pixels = dib.get(40..end)?;
    if dib.len() != end.checked_next_multiple_of(4096)?
        || dib[end..].iter().any(|&b| b != 0)
        || pixels.as_chunks::<4>().0.iter().any(|px| px[3] != 0)
    {
        return None;
    }
    Some((width, height, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (ObjectEmbeddingFrameCandidate, Vec<u8>) {
        let mut row = [0; 46];
        row[8] = 1;
        row[14] = 26;
        row[18] = 53;
        let frame =
            ObjectEmbeddingFrameCandidate::new(EMBEDDING_INFO_PATH, 0, 16, &row, "", &[0; 80])
                .unwrap();
        let mut bytes = vec![0; 32 + 4096];
        bytes[..4].copy_from_slice(b"DIB\0");
        bytes[30] = 20;
        bytes[32] = 40;
        bytes[36] = 1;
        bytes[40] = 2;
        bytes[44] = 1;
        bytes[46] = 32;
        bytes[52] = 8;
        bytes[72..80].copy_from_slice(&[255, 0, 0, 0, 0, 0, 255, 0]);
        (frame, bytes)
    }

    #[test]
    fn dib_checks_extents_padding_and_image_budget() {
        let (frame, bytes) = sample();
        let read = |bytes: &[u8], limits: ParseLimits| {
            EmbeddedDib::parse(frame.clone(), bytes, &mut limits.resource_budget())
        };
        let limits = ParseLimits::DEFAULT;
        assert!(read(&bytes, limits).unwrap().is_some());
        for i in [0, 30, 32, 36, 40, 44, 46, 48, 52, 56, 75, 80] {
            let mut bad = bytes.clone();
            bad[i] ^= 1;
            assert!(read(&bad, limits).unwrap().is_none());
        }
        assert!(read(&bytes[..bytes.len() - 1], limits).unwrap().is_none());
        for limits in [
            limits.with_max_images(0),
            limits.with_max_image_bytes(7),
            limits.with_max_image_pixels(1),
        ] {
            assert!(matches!(
                read(&bytes, limits),
                Err(Error::ResourceLimit { .. })
            ));
        }
    }

    #[cfg(feature = "bitmap-images")]
    #[test]
    fn dib_projects_bottom_up_bgrx_as_top_down_rgb() {
        let (frame, bytes) = sample();
        let dib = EmbeddedDib::parse(frame, &bytes, &mut ParseLimits::DEFAULT.resource_budget())
            .unwrap()
            .unwrap();
        let url = dib.png_uri().unwrap();
        let bytes = BASE64_STANDARD
            .decode(url.strip_prefix("data:image/png;base64,").unwrap())
            .unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert_eq!(decoded.dimensions(), (1, 2));
        assert_eq!(decoded.as_raw(), &[255, 0, 0, 0, 0, 255]);
    }
}
