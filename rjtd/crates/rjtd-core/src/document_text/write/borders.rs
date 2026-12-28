//! Paint for verified 008f junctions only. Property numbers 1..=6 and
//! 15..=17 have different meanings in ordinary character runs.
use super::*;
use crate::document_text::{
    DocumentTextStyleResolver as Resolver, DocumentTextStyleTypedValue as Value,
};
use Value::{U8, U16, U32};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JtdRulePreset {
    Thin,
    Thick,
    Dashed,
}

/// A uniform grid pen and per-cell visible sides. Bits from low to high
/// are top, right, bottom, left. Both owners must agree on a shared side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JtdTablePaint {
    pub preset: JtdRulePreset,
    pub color: [u8; 3],
    pub edges: Vec<Vec<u8>>,
}

fn at(header: usize, col: usize) -> usize {
    header + 9 + col * 4
}

impl JtdTablePaint {
    fn changes(&self, t: &JtdTableSource) -> Option<Vec<styles::StyleChange>> {
        let n = t.rows.len();
        let cols = t.rows.first()?.cells.len();
        if self.edges.len() != n || self.edges.iter().any(|r| r.len() != cols) {
            return None;
        }
        for (i, row) in self.edges.iter().enumerate() {
            for (j, &s) in row.iter().enumerate() {
                if s > 15
                    || i > 0 && (s & 1 != 0) != (self.edges[i - 1][j] & 4 != 0)
                    || j > 0 && (s & 8 != 0) != (row[j - 1] & 2 != 0)
                {
                    return None;
                }
            }
        }
        let [r, g, b] = self.color;
        let color = U32(u32::from_le_bytes([r, g, b, 0]));
        let preset = U16(match self.preset {
            JtdRulePreset::Thin => 0,
            JtdRulePreset::Thick => 3,
            JtdRulePreset::Dashed => 4,
        });
        let mut changes = Vec::new();
        for i in 0..=n {
            let boundary = t.rows.get(i).map_or(t.footer, |r| r.boundary);
            for header in std::iter::once(boundary).chain(
                t.rows
                    .get(i)
                    .into_iter()
                    .flat_map(|r| std::iter::once(r.geometry).chain(r.extra_lines.iter().copied())),
            ) {
                for j in 0..=cols {
                    let vertical = |r: usize| {
                        if j == cols {
                            self.edges[r][j - 1] & 2 != 0
                        } else {
                            self.edges[r][j] & 8 != 0
                        }
                    };
                    let up = if header == boundary {
                        i > 0 && vertical(i - 1)
                    } else {
                        vertical(i)
                    };
                    let down = i < n && vertical(i);
                    let right = header == boundary
                        && j < cols
                        && if i == n {
                            self.edges[i - 1][j] & 4 != 0
                        } else {
                            self.edges[i][j] & 1 != 0
                        };
                    let mut values = Vec::with_capacity(9);
                    for (d, on) in [up, down, right].into_iter().enumerate() {
                        let d = d as u8;
                        values.extend([
                            (d + 1, preset, U16(if d == 1 { 0 } else { 0xffff })),
                            (d + 4, U8(u8::from(!on)), U8(0)),
                            (d + 15, color, U32(u32::MAX)),
                        ]);
                    }
                    let pos = at(header, j) - 16;
                    changes.push(styles::StyleChange {
                        junction: true,
                        range: pos..pos + 1,
                        values,
                    });
                }
            }
        }
        Some(changes)
    }
}

fn paint(resolver: &Resolver, t: &JtdTableSource) -> Option<JtdTablePaint> {
    let get = |unit, id| resolver.uniform_value_in_range(unit, unit + 1, id);
    let preset = match get(at(t.rows.first()?.geometry, 0), 1)? {
        U16(0) => JtdRulePreset::Thin,
        U16(3) => JtdRulePreset::Thick,
        U16(4) => JtdRulePreset::Dashed,
        _ => return None,
    };
    let U32(bgr) = get(at(t.rows[0].geometry, 0), 15)? else {
        return None;
    };
    let [r, g, b, 0] = bgr.to_le_bytes() else {
        return None;
    };
    let visible = |u, k| match get(u, k)? {
        U8(0) => Some(1),
        U8(1) => Some(0),
        _ => None,
    };
    let mut edges = Vec::new();
    for (i, row) in t.rows.iter().enumerate() {
        let next = t.rows.get(i + 1).map_or(t.footer, |r| r.boundary);
        let mut mask = Vec::new();
        for j in 0..row.cells.len() {
            mask.push(
                visible(at(row.boundary, j), 6)?
                    | (visible(at(row.geometry, j + 1), 5)? << 1)
                    | (visible(at(next, j), 6)? << 2)
                    | (visible(at(row.geometry, j), 5)? << 3),
            );
        }
        edges.push(mask);
    }
    let result = JtdTablePaint {
        preset,
        color: [r, g, b],
        edges,
    };
    for change in result.changes(t)? {
        if !change
            .values
            .iter()
            .all(|&(id, v, _)| get(change.range.start + 16, id) == Some(v))
        {
            return None;
        }
    }
    Some(result)
}

pub fn read_table_paint(data: &[u8]) -> Option<Vec<Option<JtdTablePaint>>> {
    let grids = read_table_sources(data)?;
    let resolver = Resolver::from_document_text_bytes(data);
    if resolver.truncated() {
        return None;
    }
    Some(grids.iter().map(|t| paint(&resolver, t)).collect())
}

pub fn restyle_table_paint(
    data: &[u8],
    edits: &[Option<JtdTablePaint>],
    limit: usize,
) -> Result<RewrittenDocumentText> {
    check_limit(data.len(), limit)?;
    let grids = read_table_sources(data).ok_or_else(invalid)?;
    if grids.len() != edits.len() {
        return Err(invalid());
    }
    let mut changes = Vec::new();
    for (t, edit) in grids.iter().zip(edits) {
        if let Some(style) = edit {
            // Bound work independently of compressible empty cells.
            let n = (t
                .rows
                .iter()
                .map(|r| 2 + r.extra_lines.len())
                .sum::<usize>()
                + 1)
                * (1 + t.rows[0].cells.len());
            check_limit(
                changes.len().saturating_add(n).saturating_mul(64),
                limit.min(8 * 1024 * 1024),
            )?;
            changes.extend(style.changes(t).ok_or_else(invalid)?);
        }
    }
    if changes.is_empty() {
        return Err(invalid());
    }
    let result = character::finish_styles(data, &changes, limit)?;
    let actual = read_table_paint(result.bytes()).ok_or_else(invalid)?;
    if actual.len() != edits.len()
        || edits
            .iter()
            .zip(actual)
            .any(|(want, got)| want.is_some() && want != &got)
    {
        return Err(invalid());
    }
    Ok(result)
}
