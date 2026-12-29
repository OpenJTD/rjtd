//! A bounded GCI profile with both outline paths and TextOut records.
//! Keep its coordinates local to the snapshot. A saved frame and matching
//! JSEQ text runs are separately required to place it on a page.
use crate::*;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Glyph {
    ch: char,
    x: u32,
    y: u32,
    size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct FormulaSnapshot {
    glyphs: Vec<Glyph>,
    open_curves: Vec<ObjectEmbeddedPressVectorPathCandidate>,
    bars: Vec<ObjectEmbeddedPressVectorSegmentCandidate>,
}

struct Packets<'a> {
    rest: &'a [u8],
    count: u32,
}

impl<'a> Packets<'a> {
    fn take(&mut self, kind: u32) -> Option<&'a [u8]> {
        let size = read_le32_at(self.rest, 0)? as usize;
        if size < 8 || !size.is_multiple_of(4) || read_le32_at(self.rest, 4)? != kind {
            return None;
        }
        let payload = self.rest.get(8..size)?;
        self.count = self.count.checked_sub(1)?;
        self.rest = &self.rest[size..];
        Some(payload)
    }

    fn expect(&mut self, kind: u32, words: &[u32]) -> Option<()> {
        self.take(kind)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .eq(words.iter().copied())
            .then_some(())
    }

    fn glyph(&mut self, width: u32, height: u32) -> Option<Glyph> {
        let font = self.take(0x94)?;
        if font.len() != 236
            || read_le32_at(font, 0)? != 228
            || read_le32_at(font, 4)? != 16
            || read_le32_at(font, 8)? != 0
            || read_le32_at(font, 12)? != 0xffffff
            || read_le32_at(font, 20)? != 36
            || read_le32_at(font, 24)? != 140
            || read_le32_at(font, 28)? != 172
            || read_le32_at(font, 60)? != 400
            || font[64..68] != [0, 0, 0, 0x80]
            || decode_utf16le_c_string(&font[72..136])? != "ＭＳ 明朝"
            || read_le32_at(font, 180)? != 56
            || read_le32_at(font, 184)? != 0
            || read_le32_at(font, 192)? != 1024
            || read_le32_at(font, 196)? != 1024
        {
            return None;
        }
        let size = read_le32_at(font, 188)?;
        self.expect(0x60, &[16, 0])?;
        self.expect(0x40, &[1])?;
        let p = self.take(0xc8)?;
        if p.len() != 40
            || p[8..16] != [0; 8]
            || read_le32_at(p, 16)? != 4
            || read_le32_at(p, 20)? != 1
            || p[24..36] != [0; 12]
        {
            return None;
        }
        let (x, y) = embedded_press_path_point(p, 0, width, height)?;
        let ch = char::from_u32(read_le32_at(p, 36)?)?;
        if !matches!(ch, '０'..='９' | '÷' | '＋' | '－')
            || !(100..=1000).contains(&size)
            || x.checked_add(size)? > width
            || y.checked_add(size)? > height
        {
            return None;
        }
        self.expect(0x60, &[3, 0])?;
        self.expect(0x65, &[16])?;
        Some(Glyph { ch, x, y, size })
    }

    fn curve(
        &mut self,
        width: u32,
        height: u32,
    ) -> Option<Option<ObjectEmbeddedPressVectorPathCandidate>> {
        self.expect(0x82, &[28, 16, 0, 0xffffff, 0, 16, 0, 0, 0])?;
        self.expect(0x70, &[44, 17, 0, 1, 0, 0, 1, 28, 0, 0, 0, 0, 0])?;
        self.expect(0x60, &[16, 0])?;
        self.expect(0x60, &[17, 0])?;
        let p = self.take(EMBEDDED_PRESS_RECORD_TEXTURE_BEZIER)?;
        let points = embedded_press_record_points(p, 12, width, height)?;
        let open = match (p.len(), points.len(), read_le32_at(p, 8)?) {
            // An open delimiter has no matching outline. Closing the path
            // here would draw a vertical chord through the parenthesis.
            (92, 10, 0) => {
                let mut path = ObjectEmbeddedPressVectorPathBuilder::new(Vec::new());
                push_embedded_press_curve(&mut path, &points, false);
                Some(path.finish()?)
            }
            // Each radical has a second, identical sequence of cubic points.
            // Use the existing outline only once, after comparing both copies.
            (332, 40, 1) => {
                self.expect(EMBEDDED_PRESS_RECORD_BEGIN_PATH, &[])?;
                self.expect(EMBEDDED_PRESS_RECORD_MOVE_TO, &[points[0].0, points[0].1])?;
                for triple in p[20..].as_chunks::<24>().0 {
                    let q = self.take(EMBEDDED_PRESS_RECORD_BEZIER_TO)?;
                    if read_le32_at(q, 0)? != 3
                        || read_le32_at(q, 4)? != 24
                        || q.get(8..)? != triple
                    {
                        return None;
                    }
                }
                self.expect(EMBEDDED_PRESS_RECORD_MOVE_TO, &[points[39].0, points[39].1])?;
                self.expect(EMBEDDED_PRESS_RECORD_END_PATH, &[])?;
                None
            }
            _ => return None,
        };
        self.expect(0x65, &[16])?;
        self.expect(0x65, &[17])?;
        Some(open)
    }

    fn bar(
        &mut self,
        width: u32,
        height: u32,
    ) -> Option<ObjectEmbeddedPressVectorSegmentCandidate> {
        let pen = self.take(0xb2)?;
        if pen.len() != 48
            || read_le32_at(pen, 0)? != 40
            || read_le32_at(pen, 4)? != 16
            || read_le32_at(pen, 16)? != 20
            || read_le32_at(pen, 32)? != 20
        {
            return None;
        }
        self.expect(0x60, &[16, 0])?;
        let p = self.take(0xca)?;
        let (x, y) = embedded_press_path_point(p, 0, width, height)?;
        let (right, end) = embedded_press_path_point(p, 8, width, height)?;
        if p.len() != 16 || x >= right || y != end {
            return None;
        }
        self.expect(0x65, &[16])?;
        Some(ObjectEmbeddedPressVectorSegmentCandidate::new(
            x, y, right, end,
        ))
    }
}

impl FormulaSnapshot {
    pub(crate) fn read(
        bytes: &[u8],
        snapshot: &ObjectEmbeddedPressSnapshotCandidate,
    ) -> Option<Self> {
        let rest = bytes.get(EMBEDDED_PRESS_SNAPSHOT_RECORD_OFFSET..)?;
        if bytes.len() > 64 * 1024
            || bytes.get(44..48)? != b"GCI\0"
            || snapshot.body_length_candidate() as usize != bytes.len() - 32
            || snapshot.payload_length_candidate() as usize != rest.len()
            || snapshot.object_count_candidate() != 17
        {
            return None;
        }
        let mut packets = Packets {
            rest,
            count: snapshot.object_table_offset_candidate(),
        };
        packets.expect(0x3c, &[0xcc])?;
        packets.expect(0x24, &[0, 0, 1])?;
        let (w, h) = (snapshot.width(), snapshot.height());
        let mut projection = Self::default();
        let mut outlines = 0;
        while !packets.rest.is_empty() {
            match read_le32_at(packets.rest, 4)? {
                0x94 => projection.glyphs.push(packets.glyph(w, h)?),
                0x82 => match packets.curve(w, h)? {
                    Some(path) => projection.open_curves.push(path),
                    None => outlines += 1,
                },
                0xb2 => projection.bars.push(packets.bar(w, h)?),
                _ => return None,
            }
        }
        (packets.count == 0
            && !projection.glyphs.is_empty()
            && outlines > 0
            && outlines == snapshot.vector_paths().len())
        .then_some(projection)
    }

    pub(crate) fn matches(&self, formula: &ObjectJseq3FormulaCandidate) -> bool {
        self.glyphs.iter().map(|g| g.ch).eq(formula
            .text_runs()
            .iter()
            .flat_map(|run| run.text().chars()))
    }

    pub(crate) fn push_svg(
        &self,
        svg: &mut String,
        snapshot: &ObjectEmbeddedPressSnapshotCandidate,
        frame: &ObjectEmbeddingFrameCandidate,
        [x, y, w, h]: [f32; 4],
        row: u16,
        fallback: &str,
    ) {
        let id = frame.embedding_index();
        let clip = format!("rjtd-jseq-formula-clip-{id}");
        let scale = hundredth_millimeters_to_css_px(1);
        let context = EmbeddedPressPageContext {
            x,
            y,
            scale_x: scale,
            scale_y: scale,
        };
        svg.push_str(&format!(
            "<g class=\"rjtd-jseq-formula-projection\" data-source=\"jseq3EmbeddedPressSnapshot\" data-projection=\"jseqFormulaPathProjection\" data-embedding-index=\"{id}\" data-frame-ref=\"{}\" data-frame-y-basis=\"lineMarkFrame\" data-frame-y-source-record-index=\"{row}\" data-decoded=\"false\" data-geometry-decoded=\"false\" data-placement-proven=\"false\" data-renderable=\"true\"><defs><clipPath id=\"{clip}\"><rect x=\"{x:.3}\" y=\"{y:.3}\" width=\"{w:.3}\" height=\"{h:.3}\"/></clipPath></defs>",
            frame.frame_ref()));
        push_jseq_formula_vector_segment_svg(svg, self.bars.iter(), &clip, x, y, scale, scale);
        svg.push_str(&format!(
            "<g class=\"rjtd-jseq-formula-paths\" clip-path=\"url(#{clip})\">"
        ));
        for path in snapshot.vector_paths() {
            push_embedded_press_vector_path_svg(
                svg,
                "rjtd-jseq-formula-path",
                path,
                context,
                "#111111",
                "evenodd",
                None,
            );
        }
        for path in &self.open_curves {
            push_embedded_press_vector_path_svg_with_stroke(
                svg,
                "rjtd-jseq-formula-delimiter",
                path,
                context,
                "none",
                "evenodd",
                "#111111",
                16.0 * scale,
                None,
            );
        }
        svg.push_str(&format!("</g><g class=\"rjtd-jseq-formula-text-projection\" data-source=\"JSEQ3Contents+EmbeddedPress\" data-embedding-index=\"{id}\" data-decoded=\"false\" data-placement-proven=\"false\">"));
        let family = escape_xml(&format!("'ＭＳ 明朝', {fallback}"));
        for g in &self.glyphs {
            let left = x + g.x as f32 * scale;
            let top = y + g.y as f32 * scale;
            let size = g.size as f32 * scale;
            svg.push_str(&format!("<text class=\"rjtd-jseq-formula-text\" x=\"{left:.3}\" y=\"{top:.3}\" dominant-baseline=\"text-before-edge\" font-family=\"{family}\" font-size=\"{size:.3}\" fill=\"#111111\">{}</text>",g.ch));
        }
        svg.push_str("</g></g>");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(out: &mut Vec<u8>, kind: u32, words: &[u32]) {
        let len = 8 + 4 * words.len() as u32;
        out.extend(
            [len, kind]
                .iter()
                .chain(words)
                .flat_map(|v| v.to_le_bytes()),
        );
    }

    #[test]
    fn text_out_requires_a_complete_cell_and_font_selection() {
        let mut font = [0u32; 59];
        font[..8].copy_from_slice(&[228, 16, 0, 0xffffff, 0, 36, 140, 172]);
        font[15] = 400;
        font[16] = 0x80000000;
        for (i, c) in "ＭＳ 明朝".encode_utf16().enumerate() {
            font[18 + i / 2] |= u32::from(c) << (16 * (i % 2));
        }
        font[45..50].copy_from_slice(&[56, 0, 300, 1024, 1024]);
        let mut bytes = Vec::new();
        packet(&mut bytes, 0x94, &font);
        packet(&mut bytes, 0x60, &[16, 0]);
        packet(&mut bytes, 0x40, &[1]);
        packet(
            &mut bytes,
            0xc8,
            &[200, 100, 0, 0, 4, 1, 0, 0, 0, '９' as u32],
        );
        packet(&mut bytes, 0x60, &[3, 0]);
        packet(&mut bytes, 0x65, &[16]);
        let read = |rest: &[u8], w, h| Packets { rest, count: 6 }.glyph(w, h);
        assert_eq!(
            read(&bytes, 500, 400),
            Some(Glyph {
                ch: '９',
                x: 200,
                y: 100,
                size: 300
            })
        );
        assert!(read(&bytes, 499, 400).is_none());
        assert!(read(&bytes, 500, 399).is_none());
        for n in 0..bytes.len() {
            assert!(read(&bytes[..n], 500, 400).is_none());
        }
        bytes[244 + 8] = 17;
        assert!(read(&bytes, 500, 400).is_none());
    }

    #[test]
    fn repeated_cubic_points_must_agree_and_delimiters_stay_open() {
        for closed in [false, true] {
            let mut bytes = Vec::new();
            packet(&mut bytes, 0x82, &[28, 16, 0, 0xffffff, 0, 16, 0, 0, 0]);
            packet(
                &mut bytes,
                0x70,
                &[44, 17, 0, 1, 0, 0, 1, 28, 0, 0, 0, 0, 0],
            );
            packet(&mut bytes, 0x60, &[16, 0]);
            packet(&mut bytes, 0x60, &[17, 0]);
            let n = if closed { 40 } else { 10 };
            let points = (0..2 * n).collect::<Vec<_>>();
            let mut curve = vec![n, n * 8, u32::from(closed)];
            curve.extend(&points);
            packet(&mut bytes, 0xc6, &curve);
            let at = bytes.len();
            if closed {
                packet(&mut bytes, 0x4c, &[]);
                packet(&mut bytes, 0xd0, &points[..2]);
                for triple in points[2..].as_chunks::<6>().0 {
                    packet(&mut bytes, 0xd7, &[&[3, 24], triple.as_slice()].concat());
                }
                packet(&mut bytes, 0xd0, &points[78..]);
                packet(&mut bytes, 0x4d, &[]);
            }
            packet(&mut bytes, 0x65, &[16]);
            packet(&mut bytes, 0x65, &[17]);
            let read = |rest: &[u8]| {
                Packets {
                    rest,
                    count: if closed { 24 } else { 7 },
                }
                .curve(80, 80)
            };
            let open = read(&bytes).unwrap();
            if closed {
                assert!(open.is_none());
                bytes[at + 8 + 16 + 16] ^= 1;
                assert!(read(&bytes).is_none());
            } else {
                let path = open.unwrap();
                assert_eq!(path.commands().len(), 4);
                assert!(matches!(
                    path.commands().last(),
                    Some(ObjectEmbeddedPressVectorPathCommandCandidate::CubicTo { .. })
                ));
            }
        }
    }
}
