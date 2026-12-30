//! Text-frame candidates on pages already admitted by physical row evidence.
//! Use directory IDs for ownership. The text block order may differ from the
//! allocation order, and an empty directory entry still occupies a frame.
mod classic;
pub(super) use classic::classic_body;
pub(crate) use classic::classic_paragraph;
mod panel;
mod styled;
use super::*;
use rjtd_core::document_text::DocumentTextStyleResolver;
use rjtd_core::document_text::{layout_box_text_spans, map_document_text_content};

#[derive(Clone, Copy)]
pub(crate) struct FrameAnchor {
    pub(crate) parent: Option<u16>,
    pub(crate) id: u16,
    pub(crate) page: usize,
    pub(crate) x: u32,
    pub(crate) y: u32,
}

impl DocumentTextFlowEvent {
    pub(crate) fn frame_anchor_id(&self) -> Option<u16> {
        match self.raw_words() {
            [28, 0, 14, 0, 48, 65535, 0x507, 18, id, 0, 14, 0, 0, 31]
                if self.kind() == DocumentTextFlowKind::Record =>
            {
                Some(*id)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Metrics {
    font: u32,
    pitch: u32,
    inset: [u32; 4],
    vertical: bool,
    profile: Option<styled::Profile>,
    face: Option<(u16, u16)>,
    panel: Option<panel::Panel>,
}

impl Metrics {
    fn face(bytes: &[u8]) -> Option<(u16, u16)> {
        if bytes.len() != 75
            || !bytes.starts_with(&[3, 0, 0xff, 0, 0])
            || bytes.get(23..27)? != [0, 100, 0, 100]
        {
            return None;
        }
        let id = read_be16_at(bytes, 7)?;
        (id < 0xfffd && read_be16_at(bytes, 9)? == id).then_some((id, read_be16_at(bytes, 21)?))
    }

    // Read length-bounded properties only in the observed 6668 profile.
    // A frame's corner radius and text insets are independent properties.
    fn fields(record: &[u8]) -> Option<(&[u8], &[u8])> {
        if record.get(..12)? != [2, 1, 0, 8, 255, 255, 255, 255, 255, 255, 255, 255]
            || read_be16_at(record, 12)? != 0x6668
        {
            return None;
        }
        let len = read_be32_at(record, 14)? as usize;
        let (fields, tail) = record.get(18..)?.split_at_checked(len)?;
        // A bounded 0404 attachment follows the fixed 0401 and 0403
        // records in some decorated text frames. Read only the checked subset.
        if !(tail.len() == 100 || (tail.len() == 956 && read_be32_at(tail, 100)? == 0x04040354))
            || read_be32_at(tail, 0)? != 0x04010054
            || read_be32_at(tail, 88)? != 0x04030008
        {
            return None;
        }
        Some((fields, tail))
    }

    fn read(record: &[u8]) -> Option<Self> {
        let (mut fields, tail) = Self::fields(record)?;
        let (mut size, mut gap, mut padding) = (None, None, None);
        let mut vertical = false;
        let mut font_style = None;
        let (mut cols, mut lines) = (None, None);
        while fields != [255, 255, 0, 0] {
            let tag = read_be16_at(fields, 0)?;
            let len = usize::from(read_be16_at(fields, 2)?);
            let (value, rest) = fields.get(4..)?.split_at_checked(len)?;
            fields = rest;
            match tag {
                0x6004
                    if size.is_none()
                        && (matches!(value, [3, 0, 0xff | 0xf7, 0, 0, ..])
                            || (value.len() == 75 && value.starts_with(&[3, 1, 0xff, 0, 0]))) =>
                {
                    size = Some(u32::from(read_be16_at(value, 5)?));
                    font_style = Some(value);
                }
                0x6009 if gap.is_none() && value.starts_with(&[255, 1]) => {
                    gap = Some(u32::from(read_be16_at(value, 2)?));
                    if value.len() == 41 && value[4..11] == [1, 0, 0, 1, 0, 0, 1] {
                        cols = read_be16_at(value, 11);
                    }
                }
                0x6006 if padding.is_none() => {
                    let mut insets = [0; 4];
                    let (&mask, mut values) = value.split_first()?;
                    if mask & !0x3d != 0 {
                        return None;
                    }
                    if mask & 1 != 0 {
                        values = values.strip_prefix(&[1])?;
                        vertical = true;
                    }
                    for (i, inset) in insets.iter_mut().enumerate() {
                        if mask & (4 << i) != 0 {
                            *inset = u32::from(read_be16_at(values, 0)?);
                            values = values.get(2..)?;
                        }
                    }
                    if !values.is_empty() {
                        return None;
                    }
                    padding = Some(insets);
                }
                0x6007 if lines.is_none() && value.starts_with(&[3, 0]) => {
                    lines = Some((3, read_be16_at(value, 2)?));
                }
                0x6007 if lines.is_none() && matches!(value, [2, _, _]) => {
                    lines = Some((2, read_be16_at(value, 1)?));
                }
                0x6005 | 0x6007 => {}
                _ => return None,
            }
        }
        let font = size?;
        (font > 0).then_some(Self {
            font,
            pitch: font + gap?,
            inset: padding.unwrap_or([0; 4]),
            vertical,
            profile: styled::Profile::read(tail, cols, lines, font_style?),
            face: Self::face(font_style?),
            panel: panel::Panel::read(tail),
        })
    }
}

struct BoxSource<'a> {
    frame: &'a ObjectFrameRecordCandidate,
    record: &'a LayoutBoxRecordCandidate,
    metrics: Metrics,
    content: &'a [u8],
    start: usize,
}

pub(crate) struct RecordedBoxes {
    pub(crate) pages: BTreeMap<usize, LayoutBoxTextProjection>,
    pub(crate) children: Vec<FrameAnchor>,
}

pub(crate) fn recorded_box_text(
    doc: &Document,
    layout: PageLayout,
    anchors: &[FrameAnchor],
) -> Option<RecordedBoxes> {
    if anchors.is_empty() {
        return None;
    }
    let bytes = raw_stream_bytes(doc, LAYOUT_BOX_TEXT_PATH)?;
    let properties = raw_stream_bytes(doc, LAYOUT_BOX_PATH)?;
    let records = layout_box_record_candidates(properties);
    if records.first()?.byte_start != 8 {
        return None;
    }
    let frames = layout_box_frame_records(doc, records.len(), records.len())?;
    let entries = layout_box_text_spans(bytes, frames.len())?;
    let styles = DocumentTextStyleResolver::from_layout_box_bytes(bytes, frames.len());
    let mut sources = BTreeMap::new();
    for ((frame, record), (id, span)) in frames.into_iter().zip(&records).zip(entries) {
        if frame.object_id() != id
            || frame.width() == 0
            || frame.height() == 0
            || [26, 30, 34, 38]
                .into_iter()
                .any(|at| read_be16_at(frame.raw_bytes(), at) != Some(0))
        {
            return None;
        }
        let metrics = Metrics::read(properties.get(record.byte_start..record.byte_end)?)?;
        let (content, start) = match span {
            Some(s) => (bytes.get(s.byte_start()..s.byte_end())?, s.unit_start()),
            None => (&[][..], 0),
        };
        sources.insert(
            id,
            BoxSource {
                frame,
                record,
                metrics,
                content,
                start,
            },
        );
    }
    let mut todo = anchors
        .iter()
        .copied()
        .map(|a| (a, None))
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    let mut nested = Vec::new();
    let mut pages = BTreeMap::new();
    let tables = raw_stream_bytes(doc, LAYOUT_BOX_TEXT_POSITION_TABLES_PATH).is_some();
    let mut index = 0;
    while let Some(&(anchor, parent)) = todo.get(index) {
        index += 1;
        let Some(source) = sources.get(&anchor.id) else {
            continue;
        };
        if !seen.insert(anchor.id) {
            return None;
        }
        if source.content.is_empty() {
            continue;
        }
        let page = pages
            .entry(anchor.page)
            .or_insert_with(|| LayoutBoxTextProjection {
                source: LAYOUT_BOX_TEXT_PATH,
                projection_kind: "recorded-frame-text-candidate",
                block_count: records.len(),
                layout_record_count: records.len(),
                position_table_present: tables,
                page_assignment_decoded: false,
                slots: Vec::new(),
                decorations: Vec::new(),
            });
        let children = source.project(layout, anchor, parent, page, doc, styles.as_ref())?;
        for child in children {
            if !sources.contains_key(&child.id) {
                nested.push(child);
                continue;
            }
            if parent.is_some() {
                return None;
            }
            todo.push((child, Some(anchor.id)));
        }
    }
    (seen.len() == sources.len() && !pages.is_empty()).then_some(RecordedBoxes {
        pages,
        children: nested,
    })
}

struct Piece<'a> {
    grid_cell: Option<(u16, u16, u16)>,
    text: &'a str,
    unit: usize,
    row: u32,
    x: f32,
    font: f32,
    ruby: bool,
}

#[derive(Default)]
struct Rows<'a> {
    fixed: bool,
    leading: BTreeMap<u32, u32>,
    pieces: Vec<Piece<'a>>,
    children: Vec<(u16, u32)>,
    row: u32,
    grid: Option<u16>,
    cell: Option<(u16, u16)>,
    used: u32,
}

impl<'a> Rows<'a> {
    fn advance(&mut self) -> Option<()> {
        self.row = self.row.checked_add(1)?;
        self.used = 0;
        self.grid = None;
        self.cell = None;
        Some(())
    }

    fn collect(
        flow: &'a DocumentTextFlow,
        width: u32,
        metrics: Metrics,
        fixed: bool,
    ) -> Option<Self> {
        let mut rows = Self {
            fixed,
            ..Self::default()
        };
        let events = flow.events();
        for (index, event) in events.iter().enumerate() {
            match event.kind() {
                DocumentTextFlowKind::Record => {
                    if let Some(id) = event.frame_anchor_id() {
                        rows.children.push((id, rows.row));
                    } else if fixed && event.record_class() == Some(0x10) {
                        let [_, _, _, _, 0x20, 4, 8, n, 8, copy, 0xffff, 0, 16, 0, 16, 31] =
                            event.verified_row_words()?
                        else {
                            return None;
                        };
                        if n != copy
                            || u32::from(*n) < metrics.font
                            || rows.used != 0
                            || rows.leading.insert(rows.row, u32::from(*n)).is_some()
                        {
                            return None;
                        }
                    } else if let Some(fields) = event.table_row_header_fields(0) {
                        if fields[0] == 0
                            || rows.grid.is_some()
                            || rows.used != 0
                            || metrics.vertical
                        {
                            return None;
                        }
                        rows.grid = Some(fields[0]);
                    } else if event.record_class() == Some(0x30) {
                        let [_, _, _, _, a, b, _, _, _, _, _, _] = event.raw_words() else {
                            return None;
                        };
                        if a > b || *b > rows.grid? || rows.cell.is_some_and(|(_, last)| last > *a)
                        {
                            return None;
                        }
                        rows.cell = Some((*a, *b));
                        rows.used = 0;
                    }
                }
                DocumentTextFlowKind::Control if event.code() == Some(14) => {
                    rows.grid?;
                    rows.advance()?;
                }
                DocumentTextFlowKind::Text | DocumentTextFlowKind::Inline => {
                    let text = event.text();
                    if text.is_empty() {
                        continue;
                    }
                    let inline = usize::from(event.kind() == DocumentTextFlowKind::Inline);
                    if event.unit_end() - event.unit_start()
                        != text.encode_utf16().count() + 2 * inline
                    {
                        return None;
                    }
                    let mut pos = event.unit_start() + inline;
                    let ruby = index >= 3
                        && events
                            .get(index - 3..index + 6)
                            .is_some_and(grouped_ruby_events);
                    if ruby && (text.trim().is_empty() || text.contains('\n') || metrics.vertical) {
                        return None;
                    }
                    for line in text.split_inclusive('\n') {
                        let body = line.strip_suffix('\n').unwrap_or(line);
                        if !body.is_empty() {
                            rows.push(body, pos, width, metrics, ruby)?;
                            if ruby {
                                let annotation = &events[index + 4];
                                if annotation.unit_end() - annotation.unit_start()
                                    != annotation.text().encode_utf16().count() + 2
                                {
                                    return None;
                                }
                                let base = rows.pieces.last()?;
                                let width =
                                    base.font * text_display_column_width(base.text) as f32 * 0.5;
                                let cols =
                                    text_display_column_width(annotation.text()).max(1) as f32;
                                let font = (base.font * 0.5).min(2.0 * width / cols);
                                rows.pieces.push(Piece {
                                    grid_cell: None,
                                    text: annotation.text(),
                                    unit: annotation.unit_start() + 1,
                                    row: base.row,
                                    x: base.x + (width - font * cols * 0.5) * 0.5,
                                    font,
                                    ruby: true,
                                });
                            }
                        }
                        pos += line.encode_utf16().count();
                        if line.ends_with('\n') && rows.grid.is_none() {
                            rows.advance()?;
                        }
                    }
                }
                _ => {}
            }
        }
        if rows.grid.is_some() {
            return None;
        }
        Some(rows)
    }

    fn push(
        &mut self,
        mut text: &'a str,
        mut unit: usize,
        width: u32,
        metrics: Metrics,
        grouped: bool,
    ) -> Option<()> {
        let (left, available) = match self.grid {
            Some(grid) => {
                let (a, b) = self.cell?;
                let at = |v| width * u32::from(v) / u32::from(grid);
                if a == b {
                    return None;
                }
                (at(a), at(b) - at(a))
            }
            None => (0, width),
        };
        if available == 0 {
            return None;
        }
        let mut capacity = if metrics.vertical {
            2
        } else {
            (available * 2 / metrics.font).max(2)
        };
        // A final Japanese stop may occupy the last half cell. The
        // ordinary fitted width below still has to stay in the inset.
        if metrics.panel.is_some_and(panel::Panel::radial)
            && text.ends_with('。')
            && self.used == 0
            && text_display_column_width(text) == capacity as usize + 1
        {
            capacity += 1;
        }
        while !text.is_empty() {
            let mut cols = 0u32;
            let mut bytes = 0;
            for c in text.chars() {
                let next = cols.checked_add(display_column_width(c) as u32)?;
                if !self.fixed
                    && self.grid.is_none()
                    && !grouped
                    && self.used.checked_add(next)? > capacity
                    && (bytes > 0 || self.used > 0)
                {
                    break;
                }
                cols = next;
                bytes += c.len_utf8();
            }
            if !self.fixed
                && self.grid.is_none()
                && (bytes == 0
                    || (grouped && self.used != 0 && self.used.checked_add(cols)? > capacity))
            {
                self.advance()?;
                continue;
            }
            let (piece, rest) = text.split_at(bytes);
            let font = if self.fixed {
                metrics.font as f32
            } else {
                (metrics.font as f32)
                    .min(2.0 * available as f32 / self.used.checked_add(cols)?.max(1) as f32)
            };
            if !piece.trim().is_empty() {
                self.pieces.push(Piece {
                    grid_cell: self.grid.zip(self.cell).map(|(g, (a, b))| (g, a, b)),
                    text: piece,
                    unit,
                    row: self.row,
                    x: left as f32 + self.used as f32 * font * 0.5,
                    font,
                    ruby: false,
                });
            }
            self.used = self.used.checked_add(cols)?;
            text = rest;
            unit += piece.encode_utf16().count();
            if !rest.is_empty() {
                self.advance()?;
            }
        }
        Some(())
    }
}

impl BoxSource<'_> {
    // Only a sequence of complete, plain horizontal paragraphs can use
    // this splitter. Do not break across controls, ruby groups or styles.
    fn measured_rows<'a>(
        &self,
        flow: &'a DocumentTextFlow,
        styles: &DocumentTextStyleResolver,
        spacing: JapaneseSpacing,
        width: u32,
    ) -> Option<Rows<'a>> {
        use rjtd_core::document_text::DocumentTextStyleTypedValue::{U8, U16};
        let (face, _) = self.metrics.face?;
        let mut rows = Rows::default();
        let mut open = false;
        let em = self.metrics.font;
        for event in flow.events() {
            match event.kind() {
                DocumentTextFlowKind::Record
                    if !open
                        && matches!(
                            event.verified_row_words(),
                            Some([28, 16, 13, 0, 0x24, 1, 1, 0xffff, 0, 13, 0, 16, 31])
                        ) =>
                {
                    continue;
                }
                DocumentTextFlowKind::Text if !open => {}
                _ => return None,
            }
            let mut unit = event.unit_start();
            if event.unit_end().checked_sub(unit)? != event.text().encode_utf16().count() {
                return None;
            }
            for line in event.text().split_inclusive('\n') {
                let mut text = line.strip_suffix('\n').unwrap_or(line);
                if !text.is_empty() {
                    let start = self.start + unit;
                    let end = start + text.encode_utf16().count();
                    let value = |k| styles.uniform_optional_value_in_range(start, end, k);
                    if !JapaneseSpacing::supports(text)
                        || !matches!(value(2)?, None | Some(U16(0)))
                        || !matches!(value(4)?, None | Some(U8(0 | 100)))
                        // A double-height caption still has an ordinary
                        // horizontal advance. The panel pass validates it.
                        || !(matches!(value(5)?, None | Some(U8(0 | 100)))
                            || value(5)? == Some(U8(200)) && value(4)? == Some(U8(100)))
                        || !matches!(value(3)?, None | Some(U16(0xffff)))
                            && value(3)? != Some(U16(face))
                    {
                        return None;
                    }
                }
                while !text.is_empty() {
                    let (part, rest) = spacing.split(text, width, em)?;
                    if !part.trim().is_empty() {
                        rows.pieces.push(Piece {
                            grid_cell: None,
                            text: part,
                            unit,
                            row: rows.row,
                            x: 0.,
                            font: em as f32,
                            ruby: false,
                        });
                    }
                    unit += part.encode_utf16().count();
                    text = rest;
                    if !rest.is_empty() {
                        rows.advance()?;
                    }
                }
                open = !line.ends_with('\n');
                if !open {
                    unit += 1;
                    rows.advance()?;
                }
            }
        }
        Some(rows)
    }

    fn project(
        &self,
        layout: PageLayout,
        anchor: FrameAnchor,
        parent: Option<u16>,
        page: &mut LayoutBoxTextProjection,
        doc: &Document,
        styles: Option<&DocumentTextStyleResolver>,
    ) -> Option<Vec<FrameAnchor>> {
        let frame = self.frame;
        let (x, y) = match read_be16_at(frame.raw_bytes(), 16)? {
            1 => (anchor.x, anchor.y),
            2 if parent.is_none() => (0, 0),
            _ => return None,
        };
        let (x, y) = (x + u32::from(frame.x()), y + u32::from(frame.y()));
        let (w, h) = (u32::from(frame.width()), u32::from(frame.height()));
        if hundredth_millimeters_to_css_px(x + w) > layout.width_px()
            || hundredth_millimeters_to_css_px(y + h) > layout.height_px()
        {
            return None;
        }
        let [top, bottom, left, right] = self.metrics.inset;
        let width = w.checked_sub(left + right)?;
        let height = h.checked_sub(top + bottom)?;
        if width == 0 || height == 0 {
            return None;
        }
        let map = map_document_text_content(self.content);
        let flow = DocumentTextFlow::from_map(LAYOUT_BOX_TEXT_PATH, self.content, &map);
        let styled =
            styles.and_then(|styles| styled::project(doc, self, &flow, styles, [x, y, w, h]));
        let face = self.metrics.face.and_then(|(id, tracking)| {
            let font = doc.source_font(id)?;
            Some((font, font.japanese_face()?, tracking))
        });
        let measured = if styled.is_none() && !self.metrics.vertical {
            face.and_then(|(_, face, tracking)| JapaneseSpacing::new(face, tracking))
                .filter(|s| s.proportional())
                .and_then(|s| self.measured_rows(&flow, styles?, s, width).map(|r| (r, s)))
        } else {
            None
        };
        let spacing = measured.as_ref().map(|(_, s)| *s);
        let plan = match styled {
            Some(plan) => plan,
            None => PlacedRows::plain(
                match measured {
                    Some((rows, _)) => rows,
                    None => Rows::collect(&flow, width, self.metrics, false)?,
                },
                self,
                styles,
                width,
                height,
            )?,
        };
        let px = |v: f32| millimeters_to_css_px(v / 100.0);
        if plan.decorations.is_empty()
            && let Some(panel) = self.metrics.panel
        {
            panel.paint(page, frame.object_id(), [x, y, w, h]);
        }
        page.decorations.extend(plan.decorations);
        let single = plan.pieces.len() == 1 && plan.children.is_empty();
        for mut piece in plan.pieces {
            let start = self.start + piece.unit;
            let end = start + piece.text.encode_utf16().count();
            let font = face.and_then(|(default, _, _)| {
                use rjtd_core::document_text::DocumentTextStyleTypedValue::U16;
                let id = match styles?.uniform_optional_value_in_range(start, end, 3)? {
                    None | Some(U16(0xffff)) => default.id(),
                    Some(U16(id @ 0..=0xfffc)) => id,
                    _ => return None,
                };
                doc.source_font(id)?.frame_family(doc)
            });
            let following = read_be16_at(self.content, (end - self.start) * 2);
            let measure = spacing.and_then(|s| {
                s.fitted(
                    &piece.text,
                    width,
                    self.metrics.font,
                    following.is_some_and(|c| !matches!(c, 10 | 28)),
                )
            });
            if spacing.is_some() && measure.is_none() {
                return None;
            }
            let underline = !self.metrics.vertical
                && !piece.ruby
                && piece.color.is_none()
                && self.plain_ink(&mut piece, &flow, styles, [width, height], single, measure);
            let (dx, dy, size) = (piece.x, piece.y, piece.size);
            let body_spacing = if plan.spaced_body {
                piece.body_spacing(self.metrics.font)
            } else {
                None
            };
            if body_spacing.is_some() {
                piece.advance = None;
            }
            let measure = measure.or(body_spacing);
            let advance = piece.advance.map_or(size, |v| v as f32);
            let length = measure.map_or_else(
                || advance * text_display_column_width(&piece.text) as f32 * 0.5,
                |s| s.width(&piece.text, advance),
            );
            if size <= 0.0
                || dx < 0.0
                || dy < -(top as f32)
                || dy + size > height as f32 + 0.1
                || dx + length > piece.right_limit(width, right, plan.spaced_body) + 0.1
            {
                return None;
            }
            page.slots.push(LayoutBoxTextSlot {
                role: if piece.ruby {
                    "frame-ruby"
                } else {
                    "frame-text"
                },
                text: piece.text,
                x: px((x + left) as f32 + dx),
                y: px((y + top) as f32
                    + dy
                    + if body_spacing.is_some() {
                        size * 0.125
                    } else {
                        0.
                    }),
                font_size: px(size),
                line_height: px(size),
                source_span: TextSourceSpan::new(start * 2, end * 2, start, end),
                block_index: self.record.index,
                layout_record_index: Some(self.record.index),
                layout_record_byte_range: Some((self.record.byte_start, self.record.byte_end)),
                layout_x_pt: None,
                layout_y_pt: None,
                layout_width_pt: None,
                inferred_origin_pt: None,
                placement_basis: "recorded-frame-anchor-candidate",
                font,
                spacing: measure,
                frame_source: Some(LayoutBoxFrameSource {
                    underline,
                    color: piece.color,
                    advance_mm100: piece.advance,
                    frame_id: anchor.id,
                    parent_frame_id: parent,
                    raw_word6: frame.object_type(),
                    record_start: frame.row_start(),
                    x_mm100: x,
                    y_mm100: y,
                }),
            });
        }
        Some(
            plan.children
                .into_iter()
                .map(|(id, dy)| FrameAnchor {
                    parent: Some(anchor.id),
                    id,
                    page: anchor.page,
                    x: x + left,
                    y: y + top + dy,
                })
                .collect(),
        )
    }
}

struct Positioned {
    text: String,
    unit: usize,
    ruby: bool,
    x: f32,
    y: f32,
    size: f32,
    advance: Option<u32>,
    color: Option<String>,
}

impl Positioned {
    // Picture-adjacent body text has an independent cell pitch.
    // Moving the glyph origins keeps the face at its original width.
    fn body_spacing(&self, em: u32) -> Option<JapaneseSpacing> {
        let size = self.size as u32;
        if size >= em || size == 0 || !JapaneseSpacing::supports(&self.text) {
            return None;
        }
        let gap = self.advance?.checked_sub(size)?.checked_mul(1024)? / size;
        if gap > 128 {
            return None;
        }
        JapaneseSpacing::marked(gap as u16)
    }

    // A single closing quote can place its trailing half-cell in the
    // reserved right inset. No ink may extend beyond the frame itself.
    fn right_limit(&self, width: u32, right: u32, spaced_body: bool) -> f32 {
        if spaced_body && self.color.is_some() && self.text == "」" && !self.ruby {
            width as f32 + (self.size * 0.5).min(right as f32)
        } else {
            width as f32
        }
    }
}

#[derive(Default)]
struct PlacedRows {
    spaced_body: bool,
    pieces: Vec<Positioned>,
    children: Vec<(u16, u32)>,
    decorations: Vec<FrameRectangle>,
}

impl PlacedRows {
    fn plain(
        rows: Rows<'_>,
        source: &BoxSource<'_>,
        styles: Option<&DocumentTextStyleResolver>,
        width: u32,
        height: u32,
    ) -> Option<Self> {
        let metrics = source.metrics;
        // A vertical frame here only admits upright, full-width glyphs.
        if metrics.vertical
            && rows
                .pieces
                .iter()
                .any(|p| p.text.chars().count() != 1 || text_display_column_width(p.text) != 2)
        {
            return None;
        }
        let vertical = metrics.vertical;
        let n = rows.pieces.last().map_or(1, |p| p.row.saturating_add(1));
        let tall = styles
            .and_then(|s| source.tall_row(&rows, s))
            .filter(|_| height / metrics.font > n);
        let n = n.checked_add(u32::from(tall.is_some()))?;
        let font = metrics.font as f32;
        let per_column = (height / metrics.font).max(1);
        let step = if vertical {
            (width as f32 / n.div_ceil(per_column) as f32).min(metrics.pitch as f32)
        } else {
            (height as f32 / n as f32).min(metrics.pitch as f32)
        };
        let mut placed = PlacedRows::default();
        for piece in rows.pieces {
            let size = piece.font.min(step);
            let (dx, dy) = if vertical {
                (
                    width as f32 - (piece.row / per_column) as f32 * step - size,
                    (piece.row % per_column) as f32 * font,
                )
            } else {
                let row = piece.row + u32::from(tall.is_some_and(|index| index < piece.row));
                let y = row as f32 * step;
                (piece.x, if piece.ruby { y - size } else { y })
            };
            placed.pieces.push(Positioned {
                text: piece.text.to_owned(),
                unit: piece.unit,
                ruby: piece.ruby,
                x: dx,
                y: dy,
                size: if tall == Some(piece.row) {
                    2. * size
                } else {
                    size
                },
                advance: (tall == Some(piece.row)).then_some(metrics.font),
                color: None,
            });
        }
        placed.children = rows
            .children
            .into_iter()
            .map(|(id, row)| (id, (row as f32 * step).round() as u32))
            .collect();
        Some(placed)
    }
}

impl DocumentFont {
    pub(crate) fn frame_family(&self, doc: &Document) -> Option<(u16, String)> {
        let mut names = Vec::new();
        self.japanese_face()?.push_families(&mut names, self.name());
        Some((self.id(), font_family_css_with_preferred(doc, names)))
    }
}

impl LayoutBoxTextSlot {
    pub(crate) fn family<'a>(&'a self, fallback: &'a str) -> &'a str {
        self.font.as_ref().map_or(fallback, |(_, css)| css.as_str())
    }
    pub(crate) fn baseline(&self) -> f32 {
        self.y + self.font_size * if self.spacing.is_some() { 0.875 } else { 1. }
    }
    pub(crate) fn frame_ink(&self) -> (&str, f32) {
        let frame = self.frame_source.as_ref();
        let color = frame.and_then(|f| f.color.as_deref()).unwrap_or("#111111");
        let advance = frame
            .and_then(|f| f.advance_mm100)
            .map(hundredth_millimeters_to_css_px)
            .unwrap_or(self.font_size);
        (color, advance)
    }
}

impl FrameRectangle {
    pub(crate) fn push_svg(&self, out: &mut String) {
        let [x, y, w, h] = self.bounds;
        let paint;
        let (fill, stroke) = if let FrameEffect::Corner(end) = &self.effect {
            let key = format!("frame-corner-{}", self.id);
            out.push_str(&format!(r#"<defs><radialGradient id="{key}" cx="100%" cy="100%" r="100%"><stop offset="0%" stop-color="{}"/><stop offset="100%" stop-color="{end}"/></radialGradient></defs>"#,self.color));
            paint = format!("url(#{key})");
            (paint.as_str(), "none")
        } else if self.stroke.is_some() {
            ("none", self.color.as_str())
        } else {
            (self.color.as_str(), "none")
        };
        let dash = if let (FrameEffect::Dotted, Some(d)) = (&self.effect, self.stroke) {
            format!(r#" stroke-dasharray="{d:.3} {d:.3}""#)
        } else {
            String::new()
        };
        out.push_str(&format!(r#"<rect class="rjtd-recorded-frame" data-frame-id="{}" data-decoded="false" data-reference-backed="true" x="{x:.3}" y="{y:.3}" width="{w:.3}" height="{h:.3}" rx="{:.3}" fill="{fill}" stroke="{stroke}" stroke-width="{:.3}"{dash}/>"#,self.id,self.radius,self.stroke.unwrap_or(0.0)));
    }

    pub(crate) fn push_layer(&self, out: &mut String, stream: &str) {
        let [x, y, w, h] = self.bounds;
        let (fill, stroke) = if self.stroke.is_some() {
            ("null".to_owned(), json_string(&self.color))
        } else {
            (json_string(&self.color), "null".to_owned())
        };
        let effect = match (&self.effect, self.stroke) {
            (FrameEffect::Corner(end), None) => format!(
                r#","gradient":{{"kind":"radial","center":[1,1],"radius":1,"endColor":{}}}"#,
                json_string(end)
            ),
            (FrameEffect::Dotted, Some(d)) => format!(r#","strokeDashArray":[{d:.3},{d:.3}]"#),
            _ => String::new(),
        };
        out.push_str(&format!(r#"{{"type":"rect","projectionKind":"recordedFrameDecoration","sourceStream":"{stream}","frameId":{},"decoded":false,"referenceBacked":true,"geometryDecoded":false,"bbox":{{"x":{x:.3},"y":{y:.3},"width":{w:.3},"height":{h:.3}}},"radius":{:.3},"fillColor":{fill}{effect},"strokeColor":{stroke},"strokeWidth":{:.3}}}"#,self.id,self.radius,self.stroke.unwrap_or(0.0)));
    }
}
