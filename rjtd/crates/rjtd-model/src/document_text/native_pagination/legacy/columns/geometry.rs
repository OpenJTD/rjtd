//! Column positions are candidates. Page assignment is independent of
//! geometry, so an unsupported section can keep its verified text ranges.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RecordedColumn {
    pub(crate) record: Option<usize>,
    pub(super) right: u32,
    pub(super) top: u32,
    pub(super) font: u16,
    pub(super) cell: Option<u16>,
}

impl RecordedColumn {
    pub(crate) fn x(self) -> f64 {
        f64::from(hundredth_millimeters_to_css_px(self.right)) - self.em() / 2.0
    }

    pub(crate) fn y(self) -> f64 {
        f64::from(hundredth_millimeters_to_css_px(self.top))
    }

    pub(crate) fn em(self) -> f64 {
        f64::from(hundredth_millimeters_to_css_px(u32::from(self.font)))
    }

    pub(crate) fn cell_pitch(self) -> Option<f32> {
        self.cell
            .map(|n| hundredth_millimeters_to_css_px(u32::from(n)))
    }

    pub(crate) fn step(self) -> f64 {
        self.cell_pitch().map_or_else(|| self.em(), f64::from)
    }

    pub(crate) fn advance(self, text: &str, font: f32) -> f64 {
        text_display_column_width(text) as f64 * f64::from(self.cell_pitch().unwrap_or(font)) / 2.0
    }
}

struct Style {
    right: u32,
    top: u32,
    bottom: u32,
    pitch: u16,
    font: u16,
}

impl Style {
    fn read(size: (u32, u32), margins: &[u8], at: usize, grid: &[u8], font: u16) -> Option<Self> {
        let [left, right, top, bottom] = page_margins_mm100_at(margins, at)?.map(u32::from);
        let pitch = font.checked_add(read_be16_at(grid, 2)?)?;
        let body_width = size.0.checked_sub(left + right)?;
        let body_height = size.1.checked_sub(top + bottom)?;
        let units = read_be16_at(grid, 5)?;
        if font == 0
            || u32::from(pitch) > body_width
            || units == 0
            || u32::from(units) * u32::from(font) > 2 * body_height + u32::from(font)
        {
            return None;
        }
        Some(Self {
            right: size.0 - right,
            top,
            bottom: size.1 - bottom,
            pitch,
            font,
        })
    }
}

pub(super) struct Geometry {
    styles: BTreeMap<u16, Style>,
}

impl Geometry {
    pub(super) fn read(doc: &Document) -> Option<Self> {
        let size = doc.page_size_mm100_candidate()?;
        let margins = document_view_style_payload(doc, 0x1002)?;
        let grid = document_view_style_payload(doc, 0x100b)?;
        // The older 0x1006 has no default size. Require the base em on
        // both ends of each page and independently in each section style.
        let font = read_be16_at(raw_stream_bytes(doc, "/PageMark")?, 12 + 38)?;
        let mut styles = BTreeMap::from([(0, Style::read(size, margins, 2, grid, font)?)]);
        for (number, record) in spacing::style_records(doc, PAGE_LAYOUT_STYLE_PATH)? {
            let field = |key| {
                let mut fields = record.subrecords().iter().filter(|s| s.code() == key);
                let payload = fields.next()?.payload();
                fields.next().is_none().then_some(payload)
            };
            let paper = field(0x4001)?;
            let margin = field(0x4002)?;
            let grid = field(0x400a)?;
            let info = field(0x4006)?;
            if page_size_mm100_from_encoded_shift8(
                read_be32_at(paper, 4)?,
                read_be32_at(paper, 8)?,
            )? != size
                || margin.len() != 41
                || margin[..3] != [0xfe, 0x80, 0]
                || !matches!(grid, [0xc3, 1, _, _, 1, _, _, 0x40, 1, 0])
                || !matches!(info, [0, 0, 0xc1, 0, 0, ..])
                || read_be16_at(info, 5)? != font
            {
                return None;
            }
            styles.insert(number, Style::read(size, margin, 3, grid, font)?);
        }
        Some(Self { styles })
    }

    pub(super) fn page(
        &self,
        mark: &[u8],
        rows: &[ShanaiLanLineMarkInterval],
        page: &[Column],
    ) -> Option<Vec<RecordedColumn>> {
        let number = read_be16_at(mark, 6)? >> 8;
        let style = self.styles.get(&number)?;
        let pitch = u32::from(style.pitch);
        let mut at = read_be32_at(mark, 16)?;
        let end = read_be32_at(mark, 50)?;
        if rows.len() != page.len()
            || rows.is_empty()
            || [38, 72]
                .into_iter()
                .any(|off| read_be16_at(mark, off) != Some(style.font))
            || [42, 76]
                .into_iter()
                .any(|off| read_be16_at(mark, off) != Some(style.pitch))
            || [28, 62]
                .into_iter()
                .any(|off| read_be16_at(mark, off) != Some(style.pitch - style.font))
        {
            return None;
        }
        let last = page.len() - 1;
        let advances = rows[..last].iter().filter(|r| r.flag_word & 8 == 0).count();
        // Section markers do not advance a column. In a continuous contents
        // block the remaining distance must divide exactly among its entries.
        let toc_count = page[..last].iter().filter(|c| c.toc.is_some()).count();
        let plain = advances.checked_sub(toc_count)?;
        let remaining = end
            .checked_sub(at)?
            .checked_sub(u32::try_from(plain).ok()?.checked_mul(pitch)?)?;
        let toc_pitch = match u32::try_from(toc_count).ok()? {
            0 if remaining == 0 => pitch,
            n if n > 0 && remaining % n == 0 && (pitch..=2 * pitch).contains(&(remaining / n)) => {
                remaining / n
            }
            _ => return None,
        };
        let mut out = Vec::with_capacity(page.len());
        for (i, (r, c)) in rows.iter().zip(page).enumerate() {
            let font = if i == 0 {
                read_be16_at(mark, 26)?
            } else if i == last {
                read_be16_at(mark, 60)?
            } else {
                style.font
            };
            let right = style.right.checked_sub(at)?;
            if font == 0 || u32::from(font) > right || u32::from(font) > style.bottom - style.top {
                return None;
            }
            out.push(RecordedColumn {
                record: Some(r.record_index),
                right,
                top: style.top,
                cell: None,
                font,
            });
            if i < last && r.flag_word & 8 == 0 {
                at = at.checked_add(if c.toc.is_some() { toc_pitch } else { pitch })?;
            }
        }
        (at == end).then_some(out)
    }
}

impl RecordedColumn {
    pub(super) fn fit(&mut self, line: &PageTextLine, height: f32, title: bool, size: f32) {
        if size.is_finite() && size > 0.0 {
            self.font = (size / FRAME_RECORD_UNIT_TO_CSS_PX).round() as u16;
        }
        if title {
            let extent = self.advance(line.text(), size);
            let top = (f64::from(height) - extent) / 2.0;
            if top > self.y() {
                self.top = (top / f64::from(FRAME_RECORD_UNIT_TO_CSS_PX)).round() as u32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_positions_require_the_saved_pitch_and_both_column_endpoints() {
        let geometry = Geometry {
            styles: BTreeMap::from([(
                1,
                Style {
                    right: 10900,
                    top: 2000,
                    bottom: 16200,
                    pitch: 599,
                    font: 353,
                },
            )]),
        };
        let rows = (0..4)
            .map(|i| ShanaiLanLineMarkInterval {
                record_index: i,
                unit_start: 10 + i,
                unit_end: 11 + i,
                flag_word: if i == 0 { 11 } else { 2 },
            })
            .collect::<Vec<_>>();
        let page = rows
            .iter()
            .map(|_| Column {
                paragraph: None,
                chars: 0..0,
                toc: None,
                position: None,
            })
            .collect::<Vec<_>>();
        let mut m = [0u8; 84];
        for (off, num) in [
            (6, 0x100u16),
            (26, 353),
            (28, 246),
            (38, 353),
            (42, 599),
            (52, 1198),
            (60, 353),
            (62, 246),
            (72, 353),
            (76, 599),
        ] {
            m[off..off + 2].copy_from_slice(&num.to_be_bytes());
        }
        let positions = geometry.page(&m, &rows, &page).unwrap();
        assert_eq!(positions[0].x(), positions[1].x());
        assert!(
            (positions[1].x() - positions[2].x() - f64::from(hundredth_millimeters_to_css_px(599)))
                .abs()
                < 0.001
        );
        assert_eq!(positions[3].right, 9702);
        assert_eq!(positions[3].record, Some(3));
        for off in [6, 16, 28, 38, 42, 52, 62, 72, 76] {
            let mut bad = m;
            bad[off] ^= 1;
            assert!(geometry.page(&bad, &rows, &page).is_none(), "offset {off}");
        }
        assert!(geometry.page(&m[..76], &rows, &page).is_none());
    }
}
