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
            1 if read_be16_at(f.raw_bytes(), 46)? == 1
                && read_be16_at(f.raw_bytes(), 54)? == 0x104 =>
            {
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
        self.plan.children.push((id, y));
        self.pictures.reserve(doc, id, y, self.metrics.width)
    }

    fn limits(&self) -> Option<(u32, u32)> {
        self.pictures
            .opening(0, self.metrics.width, self.top(), self.metrics.font)
    }

    fn text(&mut self, mut unit: usize, text: &str) -> Option<()> {
        let m = self.metrics;
        let pitch = m.width.checked_mul(2)? / m.profile.columns;
        let mut previous = None;
        for ch in text.chars() {
            if ch == '\n' {
                self.advance()?;
                previous = None;
            } else {
                let ink = m.ink(unit)?;
                if ink.size > m.font {
                    return None;
                }
                let mut advance = if matches!(m.profile.shape, Decoration::Label { .. }) {
                    ink.size
                } else {
                    pitch.checked_mul(ink.size)? / m.font
                };
                let cols = display_column_width(ch) as u32;
                let (mut start, mut width) = self.limits()?;
                if self.used2.checked_add(advance.checked_mul(cols)?)? > width * 2
                    && self.used2 != 0
                {
                    self.advance()?;
                    (start, width) = self.limits()?;
                    previous = None;
                }
                advance = advance.min((width * 2).checked_div(cols)?);
                if advance == 0 {
                    return None;
                }
                if previous == Some(ink) {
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
                    previous = Some(ink);
                }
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
