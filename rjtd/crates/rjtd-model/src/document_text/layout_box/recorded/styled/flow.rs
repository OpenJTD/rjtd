use super::*;

// Relative to the text inset. Limit a line to the larger free interval
// beside an inline picture. The size of the blank margin is in the frame.
struct Picture {
    left: u32,
    right: u32,
    top: u32,
    bottom: u32,
}

#[derive(Default)]
pub(super) struct Pictures(BTreeMap<(u32, u16), Picture>);

fn wrapping_picture(f: &ObjectFrameRecordCandidate) -> bool {
    read_be16_at(f.raw_bytes(), 8) == Some(1)
        && read_be16_at(f.raw_bytes(), 46) == Some(1)
        && read_be16_at(f.raw_bytes(), 54) == Some(0x104)
}

// Check two independent pitch candidates before placing reduced-size
// mixed text around a picture. A missing or conflicting field leaves the
// ordinary grid and the validated picture clearances in force.
pub(super) fn body_pitch(
    doc: &Document,
    flow: &DocumentTextFlow,
    m: Metrics,
    profile: Profile,
    width: u32,
) -> Option<u32> {
    let (id, tracking) = m.face?;
    let face = doc.source_font(id)?.japanese_face()?;
    if tracking > 128
        || !matches!(face, JapaneseFace::Gothic | JapaneseFace::Mincho)
        || !matches!(
            profile.shape,
            Decoration::Band(_) | Decoration::Outline { .. }
        )
    {
        return None;
    }
    let pitch = width.checked_mul(2)?.checked_div(profile.columns)?;
    let stored = m.font.checked_mul(1024 + u32::from(tracking))? / 1024;
    if stored.abs_diff(pitch) > m.font / 128 {
        return None;
    }
    let mut frames = flow.events().iter().filter_map(|e| e.frame_anchor_id());
    frames
        .any(|id| {
            doc.object_frame_records()
                .get(usize::from(id))
                .is_some_and(wrapping_picture)
        })
        .then_some(stored)
}

impl Pictures {
    pub(super) fn reserve(
        &mut self,
        doc: &Document,
        id: u16,
        y: u32,
        width_limit: u32,
    ) -> Option<()> {
        let f = doc.object_frame_records().get(usize::from(id))?;
        if f.object_id() != id || read_be16_at(f.raw_bytes(), 16)? != 1 {
            return None;
        }
        if [26, 30, 34, 38]
            .into_iter()
            .any(|at| read_be16_at(f.raw_bytes(), at) != Some(0))
        {
            return None;
        }
        match read_be16_at(f.raw_bytes(), 8)? {
            1 if wrapping_picture(f) => {
                let x = u32::from(f.x());
                let top = y.checked_add(u32::from(f.y()))?;
                let margin = u32::from(f.corner_radius());
                let width = u32::from(f.width());
                if f.height() == 0 || width == 0 || width > width_limit || margin > width {
                    return None;
                }
                let left = x.saturating_sub(margin);
                if self
                    .0
                    .insert(
                        (left, id),
                        Picture {
                            left,
                            right: x + width + margin,
                            top,
                            bottom: top.checked_add(u32::from(f.height()))?,
                        },
                    )
                    .is_some()
                {
                    return None;
                }
            }
            1 if read_be16_at(f.raw_bytes(), 46)? == 4
                && read_be16_at(f.raw_bytes(), 54)? == 0x104 => {}
            2 if read_be16_at(f.raw_bytes(), 54)? == 0x180 => {}
            4 if read_be16_at(f.raw_bytes(), 54)? == 0 => {}
            _ => return None,
        }
        Some(())
    }

    pub(super) fn opening(
        &self,
        mut start: u32,
        stop: u32,
        y: u32,
        height: u32,
    ) -> Option<(u32, u32)> {
        // Walk the union left to right, independent of anchor order.
        let bottom = y.checked_add(height)?;
        let mut best = (start, 0);
        for p in self.0.values() {
            if p.top >= bottom || p.bottom <= y || p.left >= stop || p.right <= start {
                continue;
            }
            let gap = p.left.saturating_sub(start);
            if gap > best.1 {
                best = (start, gap);
            }
            start = p.right;
        }
        if stop.saturating_sub(start) > best.1 {
            best = (start, stop - start);
        }
        (best.1 > 0).then_some(best)
    }
}

// In a reduced-size Japanese body beside an embedded picture, ordinary
// Latin words take a half-em on either side. Punctuation does not. A
// Japanese comma and an opening quote can share a cell. Offsets here are
// in half units and never modify the underlying text or its source span.
fn boundary_adjustment(left: char, right: char, em: u32) -> i32 {
    let jp = |c: char| matches!(c as u32, 0x3041..=0x30fa | 0x3400..=0x9fff);
    if jp(left) && right.is_ascii_alphanumeric() || left.is_ascii_alphanumeric() && jp(right) {
        em as i32
    } else if left == '、' && right == '「' {
        -2 * em as i32
    } else {
        0
    }
}

struct Composer<'a> {
    metrics: &'a Context<'a>,
    plan: PlacedRows,
    pictures: Pictures,
    y4: u32,
    quarters: u32,
    used2: u32,
}

impl Composer<'_> {
    fn top(&self) -> u32 {
        self.y4 / 4
    }

    fn advance(&mut self) -> Option<()> {
        self.y4 = self.y4.checked_add(self.metrics.pitch * self.quarters)?;
        self.used2 = 0;
        self.quarters = 4;
        Some(())
    }

    fn attach(&mut self, doc: &Document, id: u16) -> Option<()> {
        let y = if self.used2 == 0 {
            self.top()
        } else {
            self.y4.checked_add(self.metrics.pitch * self.quarters)? / 4
        };
        // Nonwrapping drawings can share the final occupied line. Keep
        // this projection only when the next baseline would cross the
        // text inset and the current row has sufficient horizontal room.
        let f = doc.object_frame_records().get(usize::from(id))?;
        let y = if self.used2 > 0
            && read_be16_at(f.raw_bytes(), 8)? == 4
            && read_be16_at(f.raw_bytes(), 54)? == 0
            && u32::from(f.x()) * 2 >= self.used2
            && u32::from(f.x()) + u32::from(f.width()) <= self.metrics.width
            && y + u32::from(f.y()) + u32::from(f.height()) > self.metrics.height
            && self.top() + u32::from(f.y()) + u32::from(f.height()) <= self.metrics.height
        {
            self.top()
        } else {
            y
        };
        self.plan.children.push((id, y));
        self.pictures.reserve(doc, id, y, self.metrics.width)
    }

    fn limits(&self) -> Option<(u32, u32)> {
        self.pictures
            .opening(0, self.metrics.width, self.top(), self.metrics.font)
    }

    // A uniform line that has no room for one more cell can share
    // its slack between characters. Keep short final lines unchanged.
    fn fit_wrapped(&mut self, start: u32, width: u32) -> Option<()> {
        let p = self.plan.pieces.last_mut()?;
        if p.x != start as f32
            || p.size >= self.metrics.font as f32
            || !p.text.chars().all(|c| display_column_width(c) == 2)
        {
            return Some(());
        }
        let n = u32::try_from(p.text.chars().count()).ok()?;
        let fitted = width.checked_div(n)?;
        if n >= 2 && fitted >= p.advance? && fitted <= p.size as u32 * 9 / 8 {
            p.advance = Some(fitted);
        }
        Some(())
    }

    fn text(&mut self, mut unit: usize, text: &str) -> Option<()> {
        let m = self.metrics;
        let pitch = m.width.checked_mul(2)? / m.profile.columns;
        let mut previous: Option<(Ink, u32, char)> = None;
        for ch in text.chars() {
            if ch == '\n' {
                if m.body_pitch.is_some()
                    && let Some((ink, step, _)) = previous
                    && ink.size < m.font
                {
                    let (start, width) = self.limits()?;
                    if (width * 2).saturating_sub(self.used2) < step * 2 {
                        self.fit_wrapped(start, width)?;
                    }
                }
                self.advance()?;
                previous = None;
            } else {
                let ink = m.ink(unit)?;
                if ink.size > m.font {
                    return None;
                }
                let body_pitch = m.body_pitch.filter(|_| ink.size < m.font);
                let mixed = body_pitch.is_some();
                let mut advance = if matches!(m.profile.shape, Decoration::Label { .. })
                    || mixed && ch.is_ascii_alphanumeric()
                {
                    ink.size
                } else {
                    body_pitch.unwrap_or(pitch).checked_mul(ink.size)? / m.font
                };
                let cols = display_column_width(ch) as u32;
                let (mut start, mut width) = self.limits()?;
                let delta = previous
                    .filter(|(paint, _, _)| mixed && *paint == ink)
                    .map_or(0, |(_, _, left)| boundary_adjustment(left, ch, ink.size));
                let at = self.used2.checked_add_signed(delta)?;
                // A final full glyph need not leave a tracking gap
                // in the margin. Its entire cell still has to fit.
                if mixed
                    && cols == 2
                    && at + advance * 2 > width * 2
                    && at + ink.size * 2 <= width * 2
                {
                    advance = ink.size;
                }
                let end = at.checked_add(advance.checked_mul(cols)?)?;
                let hang = mixed
                    && ch == '」'
                    && start + width == m.width
                    && end > width * 2
                    && end - width * 2 <= ink.size.min(2 * m.right_inset);
                if end > width * 2 && self.used2 != 0 && !hang {
                    if mixed {
                        self.fit_wrapped(start, width)?;
                    }
                    self.advance()?;
                    (start, width) = self.limits()?;
                    previous = None;
                } else {
                    self.used2 = at;
                    if delta != 0 || hang {
                        previous = None;
                    }
                }
                advance = advance.min((width * 2).checked_div(cols)?);
                if advance == 0 {
                    return None;
                }
                if previous.is_some_and(|(paint, step, _)| paint == ink && step == advance) {
                    self.plan.pieces.last_mut()?.text.push(ch);
                } else {
                    let y = self.top().checked_add(m.font * 7 / 8)?;
                    if y > m.height {
                        return None;
                    }
                    self.plan.pieces.push(Positioned {
                        text: ch.to_string(),
                        unit,
                        ruby: false,
                        x: start as f32 + self.used2 as f32 * 0.5,
                        y: y as f32 - ink.size as f32,
                        size: ink.size as f32,
                        advance: Some(advance),
                        color: Some(bgr(ink.color)),
                    });
                }
                previous = Some((ink, advance, ch));
                self.used2 = self.used2.checked_add(advance * cols)?;
            }
            unit += ch.len_utf16();
        }
        Some(())
    }
}

fn row_quarters(words: &[u16], shape: Decoration) -> Option<u32> {
    Some(match words {
        [_, _, _, _, 0x20, 4, 2, 0, 2, 0, 0xffff, 0, 16, 0, 16, 31] => 2,
        [_, _, _, _, 0x20, 4, 6, 0, 6, 0, 0xffff, 0, 16, 0, 16, 31] => 3,
        [_, _, _, _, 0x20, 4, 6, 0, 0, 0, 0xffff, 0, 16, 0, 16, 31] => 4,
        [_, _, _, _, 0x24, 1, 1, 0xffff, 0, 13, 0, 16, 31]
            if matches!(shape, Decoration::Label { .. }) =>
        {
            4
        }
        _ => return None,
    })
}

pub(super) fn compose(
    doc: &Document,
    m: &Context<'_>,
    flow: &DocumentTextFlow,
) -> Option<PlacedRows> {
    let mut c = Composer {
        metrics: m,
        plan: PlacedRows::default(),
        pictures: Pictures::default(),
        y4: 0,
        quarters: 4,
        used2: 0,
    };
    for event in flow.events() {
        match event.kind() {
            DocumentTextFlowKind::Text => c.text(event.unit_start(), event.text())?,
            DocumentTextFlowKind::Record => {
                if let Some(id) = event.frame_anchor_id() {
                    c.attach(doc, id)?;
                } else if c.used2 == 0 {
                    c.quarters = row_quarters(event.verified_row_words()?, m.profile.shape)?;
                } else {
                    return None;
                }
            }
            DocumentTextFlowKind::SkippedInline => {}
            _ if event.text().is_empty() => {}
            _ => return None,
        }
    }
    if let Decoration::Label { .. } = m.profile.shape {
        let [p] = c.plan.pieces.as_mut_slice() else {
            return None;
        };
        let size = p.size as u32;
        let width = p
            .advance?
            .checked_mul(text_display_column_width(&p.text) as u32)?
            / 2;
        p.x = m.width.checked_sub(width)? as f32 * 0.5;
        p.y = m.height.checked_sub(size)? as f32 * 0.5;
    }
    c.plan.spaced_body = m.body_pitch.is_some();
    Some(c.plan)
}

#[test]
fn recorded_frame_obstacles_respect_cell_boundaries_and_half_open_rows() {
    let picture = |left, right| Picture {
        left,
        right,
        top: 10,
        bottom: 20,
    };
    let pictures = Pictures(BTreeMap::from([
        ((70, 0), picture(70, 95)),
        ((10, 1), picture(10, 30)),
        ((25, 2), picture(25, 40)),
    ]));
    assert_eq!(pictures.opening(0, 100, 9, 1), Some((0, 100)));
    assert_eq!(pictures.opening(0, 100, 9, 2), Some((40, 30)));
    assert_eq!(pictures.opening(0, 50, 10, 2), Some((0, 10)));
    assert_eq!(pictures.opening(75, 90, 19, 2), None);
    assert_eq!(pictures.opening(0, 100, 20, 2), Some((0, 100)));
    assert_eq!(pictures.opening(0, 100, u32::MAX, 2), None);
}

#[test]
fn recorded_frame_leading_requires_the_entire_style_record() {
    let shape = Decoration::Band(900);
    let mut row = [28, 16, 16, 0, 0x20, 4, 6, 0, 6, 0, 0xffff, 0, 16, 0, 16, 31];
    assert_eq!(row_quarters(&row, shape), Some(3));
    row[8] = 0;
    assert_eq!(row_quarters(&row, shape), Some(4));
    row[6] = 2;
    assert_eq!(row_quarters(&row, shape), None);
    row[8] = 2;
    assert_eq!(row_quarters(&row, shape), Some(2));
    assert_eq!(row_quarters(&row[..15], shape), None);
    let label = [28, 16, 13, 0, 0x24, 1, 1, 0xffff, 0, 13, 0, 16, 31];
    assert_eq!(row_quarters(&label, shape), None);
    assert_eq!(
        row_quarters(&label, Decoration::Label { stroke: 40 }),
        Some(4)
    );
}

#[test]
fn mixed_frame_spacing_preserves_latin_words_and_bounds_the_last_quote() {
    assert_eq!(boundary_adjustment('漢', 'B', 318), 318);
    assert_eq!(boundary_adjustment('B', '1', 318), 0);
    assert_eq!(boundary_adjustment('1', 'は', 318), 318);
    assert_eq!(boundary_adjustment('B', '、', 318), 0);
    assert_eq!(boundary_adjustment('、', '「', 318), -636);
    assert_eq!(boundary_adjustment('い', '」', 318), 0);
    let mut mark = Positioned {
        text: "」".to_string(),
        unit: 0,
        ruby: false,
        x: 0.,
        y: 0.,
        size: 318.,
        advance: Some(327),
        color: Some("#000000".into()),
    };
    assert_eq!(mark.right_limit(4100, 200, false), 4100.);
    assert_eq!(mark.right_limit(4100, 0, true), 4100.);
    assert_eq!(mark.right_limit(4100, 70, true), 4170.);
    assert_eq!(mark.right_limit(4100, 200, true), 4259.);
    assert!(mark.body_spacing(423).is_some());
    assert!(mark.body_spacing(318).is_none());
    mark.text = "漢".to_string();
    mark.advance = Some(480);
    assert_eq!(mark.right_limit(4100, 200, true), 4100.);
    assert!(mark.body_spacing(423).is_none());
}
