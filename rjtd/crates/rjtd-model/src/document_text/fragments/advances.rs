//! Shared placement for source-backed horizontal rows. The PDF pass can
//! replace estimated base advances with measured widths in local coordinates.
mod japanese;
use super::*;
pub(crate) use japanese::*;

pub(crate) fn fullwidth_columns(layout: PageLayout, font: f32) -> usize {
    // Restore the source unit before dividing. Rounding the page and its
    // margins in CSS pixels can turn an exact 40-cell fit into 39.99999.
    let width = css_px_to_hundredth_millimeters(layout.body_width_px());
    let cell = css_px_to_hundredth_millimeters(font);
    width.checked_div(cell).unwrap_or(0) as usize
}

// A reading occupies half an em per independent character. Neither the
// base nor the reading can donate its unused space to the next group.
pub(crate) fn ruby_width(base: f32, reading: &str, em: f32) -> f32 {
    let units = reading
        .chars()
        .filter(|&c| !is_text_continuation(c))
        .count();
    base.max(units as f32 * em * 0.5)
}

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
        if let Some(step) = line
            .recorded_slot
            .and_then(|s| s.tracked_pitch())
            .filter(|&step| step >= font)
        {
            // Only uniform-width fragments have a single glyph pitch.
            let runs: Option<Vec<_>> = fragments
                .iter()
                .map(|f| {
                    let mut columns = f.text.chars().map(display_column_width);
                    let first = columns.next()?;
                    if first == 0 || !columns.all(|n| n == first) {
                        return None;
                    }
                    let pitch = step * first as f32 * 0.5;
                    let advance = pitch * f.text.chars().count() as f32;
                    Some(SavedRun {
                        advance,
                        width: advance,
                        pitch: Some(pitch),
                        spacing: None,
                        scale: 1.,
                        inset: 0.,
                    })
                })
                .collect();
            return Self {
                baseline_raise: 0.,
                runs: runs.unwrap_or_default(),
            };
        }
        if let Some(slot) = line.recorded_slot.filter(|s| s.uses_cell_baseline()) {
            let runs = slot
                .spacing()
                .map(|spacing| {
                    fragments
                        .iter()
                        .map(|fragment| {
                            let width = spacing.width(&fragment.text, font);
                            SavedRun {
                                width,
                                advance: width,
                                pitch: None,
                                spacing: Some(spacing),
                                inset: 0.,
                                scale: 1.,
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            return Self {
                baseline_raise: font * 0.125,
                runs,
            };
        }
        if line.indexed_top_mm100.is_none() || line.compact_format.is_some() {
            if line.native_line_mark_index.is_some()
                && line.compact_format.is_none()
                && !document.table_candidates().is_empty()
            {
                return Self {
                    baseline_raise: native_rule_baseline_raise(document, font),
                    runs: Vec::new(),
                };
            }
            return Self::default();
        }
        let runs = if let Some(grid) = FullwidthRow::fit(line, layout, font, fragments) {
            fragments.iter().map(|f| grid.run(f)).collect()
        } else {
            fixed_style_row(document, fragments, resolver, layout).unwrap_or_else(|| {
                mixed_row_advances(document, fragments, resolver, layout, measured)
            })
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
    pub(crate) spacing: Option<JapaneseSpacing>,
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
        let cells = fullwidth_columns(layout, font);
        if cells == 0 {
            return None;
        }
        let cell = width / cells as f32;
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
            .map_or(n, |r| ruby_width(n, &r.text, 1.0))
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
            spacing: None,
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

pub(crate) fn advance_em(c: char) -> f32 {
    match c {
        _ if is_text_continuation(c) => 0.0,
        '\u{ff61}'..='\u{ff9d}' => 0.5,
        _ => fallback_advance_em(c) as f32,
    }
}

impl SavedRun {
    pub fn positions(self, text: &str, font: f32) -> Vec<f64> {
        if let Some(spacing) = self.spacing {
            return spacing.positions(text, font);
        }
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

// In short mixed-style ASCII lines a single trailing word separator
// occupies about one third of the current em. Keep this estimate separate
// from literal cell padding, full-width grids and justified text.
fn fixed_word(text: &str, em: f32) -> Option<SavedRun> {
    let word = text.strip_suffix(' ').unwrap_or(text);
    if word.is_empty() || !word.bytes().all(|c| c.is_ascii_graphic()) {
        return None;
    }
    let pitch = em * 0.5;
    let width = word.len() as f32 * pitch
        + if word.len() != text.len() {
            em / 3.
        } else {
            0.
        };
    Some(SavedRun {
        width,
        advance: width,
        pitch: Some(pitch),
        spacing: None,
        scale: 1.,
        inset: 0.,
    })
}

fn fixed_style_row(
    document: &Document,
    fragments: &[PageLayerTextFragment],
    resolver: Option<&rjtd_core::document_text::DocumentTextStyleResolver>,
    layout: PageLayout,
) -> Option<Vec<SavedRun>> {
    use rjtd_core::document_text::DocumentTextStyleTypedValue::U8;
    let resolver = resolver?;
    if fragments.len() < 2
        || !document.table_candidates().is_empty()
        || resolver.truncated()
        || !resolver.diagnostics().is_empty()
    {
        return None;
    }
    let default = document_default_font_size_px(document);
    let mut runs = Vec::with_capacity(fragments.len());
    let mut total = 0.;
    for f in fragments {
        if f.ruby_annotation.is_some() {
            return None;
        }
        let span = f.source_span.as_ref()?;
        let style = document_text_character_style(document, resolver, span);
        if document
            .source_font(style.font.as_ref()?.0)?
            .japanese_face()?
            != JapaneseFace::Gothic
        {
            return None;
        }
        for key in [4, 5] {
            match (
                style.script,
                resolver.uniform_optional_value_in_range(
                    span.unit_start(),
                    span.unit_end(),
                    key,
                )?,
            ) {
                (None, None | Some(U8(0 | 100))) | (Some(_), Some(U8(50))) => (),
                _ => return None,
            }
        }
        let em = document_text_font_size(resolver, span, default)?.px * style.font_scale();
        let run = fixed_word(&f.text, em)?;
        total += run.advance;
        runs.push(run);
    }
    (total <= layout.body_width_px()).then_some(runs)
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
        let width = f
            .ruby_annotation
            .as_ref()
            .map_or(base, |r| ruby_width(base, &r.text, size.px));
        total += width;
        runs.push(SavedRun {
            width,
            advance: width,
            pitch: None,
            spacing: None,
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

#[test]
fn fixed_word_has_a_narrow_separator_but_never_collapses_padding() {
    let run = fixed_word("ABC ", 12.).unwrap();
    assert_eq!(run.positions("ABC ", 12.), [0., 6., 12., 18., 22.]);
    assert_eq!(fixed_word("ABC ", 6.).unwrap().advance, 11.);
    for text in ["   ", " A", "A  ", "X Y", "あ"] {
        assert!(fixed_word(text, 12.).is_none());
    }
}
