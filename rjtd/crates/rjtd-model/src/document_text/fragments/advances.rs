//! Shared placement for source-backed horizontal rows. The PDF pass can
//! replace estimated base advances with measured widths in local coordinates.
use super::*;

#[derive(Default)]
pub(crate) struct SavedRowMetrics {
    pub baseline_raise: f32,
    pub runs: Vec<SavedRun>,
}

impl SavedRowMetrics {
    pub fn fit(
        document: &Document,
        line: &PageTextLine,
        layout: PageLayout,
        font: f32,
        fragments: &[PageLayerTextFragment],
        resolver: Option<&rjtd_core::document_text::DocumentTextStyleResolver>,
        measured: Option<&BTreeMap<usize, f32>>,
    ) -> Self {
        if line.indexed_top_mm100.is_none() || line.compact_format.is_some() {
            return Self::default();
        }
        let runs = if let Some(grid) = FullwidthRow::fit(line, layout, font, fragments) {
            fragments.iter().map(|f| grid.run(f)).collect()
        } else {
            mixed_row_advances(document, fragments, resolver, layout, measured)
        };
        // Both grid and mixed reference rows have baselines about 7/8 em
        // below the top. This estimate changes neither row height nor pitch.
        Self {
            baseline_raise: font * 0.125,
            runs,
        }
    }
}

/// Physical rows in the controlled fullwidth profile. The marks
/// establish the breaks. Cell widths and justification remain estimates.
#[derive(Clone, Copy)]
pub(crate) struct FullwidthRow {
    cell: f32,
    gap: f32,
    end: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SavedRun {
    pub(crate) width: f32,
    pub(crate) advance: f32,
    pub(crate) pitch: Option<f32>,
    pub(crate) scale: f32,
    pub(crate) inset: f32,
}

impl FullwidthRow {
    pub(crate) fn fit(
        line: &PageTextLine,
        layout: PageLayout,
        font: f32,
        fragments: &[PageLayerTextFragment],
    ) -> Option<Self> {
        let wraps = line.fullwidth_row_continues?;
        let width = layout.body_width_px();
        let cells = (width / font).floor();
        if cells < 1.0 {
            return None;
        }
        let cell = width / cells;
        let mut used = 0.0;
        let mut groups = 0;
        for f in fragments {
            used += Self::cells(f) * cell;
            groups += if f.ruby_annotation.is_some() {
                1
            } else {
                f.char_end - f.char_start
            };
        }
        if used > width + 0.01 || groups == 0 {
            return None;
        }
        // Distribute slack only between units on a continued row. A ruby
        // group is a single unit even when the reading is much longer.
        let gap = if wraps && groups > 1 {
            ((width - used) / (groups - 1) as f32).clamp(0.0, cell)
        } else {
            0.0
        };
        Some(Self {
            cell,
            gap,
            end: line.char_end,
        })
    }

    fn cells(fragment: &PageLayerTextFragment) -> f32 {
        let n = (fragment.char_end - fragment.char_start) as f32;
        fragment
            .ruby_annotation
            .as_ref()
            .map_or(n, |r| n.max(r.text.chars().count() as f32 * 0.5))
    }

    pub(crate) fn run(self, fragment: &PageLayerTextFragment) -> SavedRun {
        let n = (fragment.char_end - fragment.char_start) as f32;
        let ruby = fragment.ruby_annotation.is_some();
        let width =
            Self::cells(fragment) * self.cell + if ruby { 0.0 } else { (n - 1.0) * self.gap };
        SavedRun {
            width,
            advance: width
                + if fragment.char_end == self.end {
                    0.0
                } else {
                    self.gap
                },
            scale: 1.0,
            pitch: Some(if n > 1.0 {
                (width - self.cell) / (n - 1.0)
            } else {
                self.cell
            }),
            inset: if n == 1.0 {
                (width - self.cell) * 0.5
            } else {
                0.0
            },
        }
    }
}

fn advance_em(c: char) -> f32 {
    match c {
        '\u{ff61}'..='\u{ff9f}' => 0.5,
        _ if is_text_continuation(c) => 0.0,
        _ => fallback_advance_em(c) as f32,
    }
}

impl SavedRun {
    pub fn positions(self, text: &str, font: f32) -> Vec<f64> {
        let mut x = self.inset;
        let mut positions = Vec::with_capacity(text.len() + 1);
        for (i, c) in text.chars().enumerate() {
            let position = self
                .pitch
                .map_or(x * self.scale, |pitch| self.inset + i as f32 * pitch);
            positions.push(f64::from(position));
            x += advance_em(c) * font;
        }
        positions.push(f64::from(self.advance));
        positions
    }
}

fn mixed_row_advances(
    document: &Document,
    fragments: &[PageLayerTextFragment],
    resolver: Option<&rjtd_core::document_text::DocumentTextStyleResolver>,
    layout: PageLayout,
    measured: Option<&BTreeMap<usize, f32>>,
) -> Vec<SavedRun> {
    let default_size = document_default_font_size_px(document);
    let mut runs = Vec::with_capacity(fragments.len());
    let mut total = 0.0;
    for f in fragments {
        let Some((resolver, span)) = resolver.zip(f.source_span.as_ref()) else {
            return Vec::new();
        };
        let Some(size) = document_text_font_size(resolver, span, default_size) else {
            return Vec::new();
        };
        let base = measured
            .and_then(|widths| widths.get(&span.unit_start()))
            .copied()
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| {
                let font =
                    size.px * document_text_character_style(document, resolver, span).font_scale();
                f.text.chars().map(|c| advance_em(c) * font).sum()
            });
        let reading = f
            .ruby_annotation
            .as_ref()
            .map_or(0.0, |r| r.text.chars().count() as f32 * size.px * 0.5);
        let width = base.max(reading);
        total += width;
        runs.push(SavedRun {
            width,
            advance: width,
            pitch: None,
            inset: (width - base) * 0.5,
            scale: 1.0,
        });
    }
    // Substituted faces may be wider. Preserve the checked row, positioning
    // both the base and the reading in the same local coordinate system.
    if total > layout.body_width_px() {
        let scale = layout.body_width_px() / total;
        for run in &mut runs {
            run.scale = scale;
            run.advance *= scale;
        }
    }
    runs
}
