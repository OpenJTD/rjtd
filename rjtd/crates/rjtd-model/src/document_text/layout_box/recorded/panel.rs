//! Decorations independent of paragraph layout. A 0404 attachment may
//! follow the fixed 0401 and 0403 blocks. Unknown paint stays opaque.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Panel {
    stroke: u32,
    corner: Option<Corner>,
    outline_radius: Option<u32>,
}

#[derive(Clone, Copy)]
struct Corner {
    start: u32,
    end: u32,
    offset: u32,
    shadow: u32,
}

impl Panel {
    pub(super) fn read(tail: &[u8]) -> Option<Self> {
        let word = |at| read_be32_at(tail, at);
        if tail.len() == 100
            && tail.get(68..88)? == [0, 0, 0, 0, 1, 15, 1, 0, 0, 1, 15, 0, 0, 0, 0, 1, 0, 0, 0, 0]
            && word(92)? == 0
            && word(24)? == 0
            && word(8)? == 40
            && word(12)? > 0
            && word(12)? == word(16)?
            && word(16)? == word(20)?
        {
            return Some(Self {
                stroke: word(8)?,
                corner: None,
                outline_radius: Some(word(12)?),
            });
        }
        let [
            0,
            mode @ (1 | 2),
            0,
            0,
            0,
            15,
            1,
            0,
            0,
            1,
            15,
            outline,
            0,
            0,
            0,
            visible,
            0,
            0,
            0,
            1,
        ] = tail.get(68..88)?
        else {
            return None;
        };
        if outline != visible
            || *visible > 1
            || word(24)? != 0
            || word(8)? != 40
            || word(92)? != u32::from(*mode)
            || word(96)? != 0xffffff
        {
            return None;
        }
        let stroke = u32::from(*visible) * word(8)?;
        let corner = match (*mode, tail.get(100..)?) {
            (1, []) => None,
            (2, extra)
                if stroke > 0
                    && extra.len() == 856
                    && word(100)? == 0x04040354
                    && [
                        word(104)?,
                        word(108)?,
                        word(112)?,
                        word(116)?,
                        word(120)?,
                        word(124)?,
                    ] == [4, 0, 100, 100, 2, 0]
                    && word(132)? == 100
                    && extra.get(40..)?.iter().all(|&b| b == 0)
                    && word(12)? == word(16)?
                    && word(16)? == word(20)?
                    && word(12)? > 0 =>
            {
                let (start, end, shadow) = (word(128)?, word(136)?, word(28)?);
                if (start | end | shadow) > 0xffffff {
                    return None;
                }
                Some(Corner {
                    start,
                    end,
                    offset: word(12)?,
                    shadow,
                })
            }
            _ => return None,
        };
        Some(Self {
            stroke,
            corner,
            outline_radius: None,
        })
    }

    pub(super) fn radial(self) -> bool {
        self.corner.is_some()
    }

    pub(super) fn paint(self, page: &mut LayoutBoxTextProjection, id: u16, [x, y, w, h]: [u32; 4]) {
        let offset = self.corner.map_or(0, |c| c.offset);
        if offset >= w.min(h) || self.stroke >= w.min(h) - offset {
            return;
        }
        let px = hundredth_millimeters_to_css_px;
        let rect = |delta: u32, inset: u32, color: String, corner_end: Option<String>| {
            let half = px(inset) * 0.5;
            FrameRectangle {
                id,
                bounds: [
                    px(x + delta) + half,
                    px(y + delta) + half,
                    px(w - offset - inset),
                    px(h - offset - inset),
                ],
                radius: 0.,
                color,
                effect: corner_end.map_or(FrameEffect::Solid, FrameEffect::Corner),
                stroke: (inset != 0).then(|| px(inset)),
            }
        };
        if let Some(r) = self.outline_radius {
            if r <= w.min(h) / 2 {
                let mut outline = rect(0, self.stroke, "#000000".into(), None);
                outline.radius = px(r);
                page.decorations.push(outline);
            }
            return;
        }
        if let Some(c) = self.corner {
            page.decorations
                .push(rect(offset, 0, styled::bgr(c.shadow), None));
            page.decorations
                .push(rect(0, 0, styled::bgr(c.start), Some(styled::bgr(c.end))));
        } else {
            page.decorations.push(rect(0, 0, "#ffffff".into(), None));
        }
        if self.stroke > 0 {
            page.decorations
                .push(rect(0, self.stroke, "#000000".into(), None));
        }
    }
}

impl BoxSource<'_> {
    // Reserve a second line for one complete 100 x 200 percent heading.
    // Mixed runs and anchored children need a more general line composer.
    pub(super) fn tall_row(
        &self,
        rows: &Rows<'_>,
        styles: &DocumentTextStyleResolver,
    ) -> Option<u32> {
        use rjtd_core::document_text::DocumentTextStyleTypedValue::{U8, U32};
        if self.metrics.vertical
            || self.metrics.panel.is_none()
            || rows.pieces.len() < 2
            || !rows.children.is_empty()
            || rows.pieces.iter().any(|p| p.ruby || p.grid_cell.is_some())
        {
            return None;
        }
        let mut tall = None;
        for p in &rows.pieces {
            let start = self.start + p.unit;
            let end = start + p.text.encode_utf16().count();
            let value = |key| styles.uniform_value_in_range(start, end, key);
            if value(5) != Some(U8(200)) {
                continue;
            }
            if value(4) != Some(U8(100))
                || value(20) != Some(U32(0x80000000))
                || styles.uniform_optional_value_in_range(start, end, 2) != Some(None)
                || p.x != 0.
                || p.font != self.metrics.font as f32
                || tall.is_some()
            {
                return None;
            }
            tall = Some(p.row);
        }
        let row = tall?;
        (rows.pieces.iter().filter(|p| p.row == row).count() == 1).then_some(row)
    }

    // The 0024 row item occurs immediately before centered captions and
    // standalone lines inside panels. Do not center a partial/wrapped run.
    pub(super) fn plain_ink(
        &self,
        p: &mut Positioned,
        flow: &DocumentTextFlow,
        styles: Option<&DocumentTextStyleResolver>,
        [width, height]: [u32; 2],
        single: bool,
        spacing: Option<JapaneseSpacing>,
    ) -> bool {
        use rjtd_core::document_text::DocumentTextStyleTypedValue::{U8, U16, U32};
        let start = self.start + p.unit;
        let range = start..start + p.text.encode_utf16().count();
        let value = |key| styles?.uniform_value_in_range(range.start, range.end, key);
        let flags = value(20);
        let after = (range.end - self.start) * 2;
        let centered = p.x == 0.
            && (after == self.content.len() || read_be16_at(self.content, after) == Some(10))
            && matches!(
                p.unit
                    .checked_sub(13)
                    .and_then(|at| flow.record_at(at))
                    .and_then(DocumentTextFlowEvent::verified_row_words),
                Some([28, 16, 13, 0, 0x24, 1, 1, 0xffff, 0, 13, 0, 16, 31])
            );
        let label = single
            && centered
            && matches!(flags, Some(U32(0x80000000 | 0x80000002)))
            && value(4) == Some(U8(100))
            && value(5) == Some(U8(200));
        if self.metrics.panel.is_none() && !label {
            return false;
        }
        if centered {
            let cells = text_display_column_width(&p.text) as f32 * 0.5;
            if label {
                let em = match styles
                    .and_then(|s| s.uniform_optional_value_in_range(range.start, range.end, 2))
                {
                    Some(Some(U16(v))) => u32::from(v),
                    Some(None) => self.metrics.font,
                    _ => 0,
                };
                if em > 0
                    && p.y + (2 * em) as f32 <= height as f32
                    && cells * em as f32 <= width as f32
                {
                    p.advance = Some(em);
                    p.size = (2 * em) as f32;
                }
            }
            let em = p.advance.map_or(p.size, |n| n as f32);
            let length = spacing.map_or(cells * em, |s| s.width(&p.text, em));
            p.x = ((width as f32 - length) * 0.5).max(0.);
        }
        if let (Some(U32(color @ 0..=0xffffff)), Some(U32(0x80000000 | 0x80000002 | 0x80000010))) =
            (value(15), flags)
        {
            p.color = Some(styled::bgr(color));
            return flags == Some(U32(0x80000010)) && value(13) == Some(U16(1));
        }
        false
    }
}

#[test]
fn recorded_corner_requires_both_stops_consistent_shadow_and_full_extent() {
    let mut b = [0u8; 956];
    for (i, v) in [
        (0, 0x04010054u32),
        (8, 40),
        (12, 100),
        (16, 100),
        (20, 100),
        (28, 0x99),
        (68, 0x00020000),
        (72, 0x000f0100),
        (76, 0x00010f01),
        (80, 1),
        (84, 1),
        (88, 0x04030008),
        (92, 2),
        (96, 0xffffff),
        (100, 0x04040354),
        (104, 4),
        (112, 100),
        (116, 100),
        (120, 2),
        (128, 0x6666ff),
        (132, 100),
        (136, 0xffffff),
    ] {
        b[i..i + 4].copy_from_slice(&v.to_be_bytes());
    }
    let corner = Panel::read(&b).unwrap().corner.unwrap();
    assert_eq!(styled::bgr(corner.start), "#ff6666");
    assert_eq!(
        (corner.end, corner.offset, corner.shadow),
        (0xffffff, 100, 0x99)
    );
    for i in 0..b.len() {
        assert!(Panel::read(&b[..i]).is_none());
    }
    for i in [
        8, 15, 24, 28, 79, 83, 93, 100, 107, 112, 117, 123, 128, 135, 136, 140, 955,
    ] {
        let mut bad = b;
        bad[i] ^= 1;
        assert!(Panel::read(&bad).is_none(), "offset {i}");
    }
}
