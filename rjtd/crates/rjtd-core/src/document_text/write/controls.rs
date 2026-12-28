//! Checked edits to framed paragraph items and paired Japanese readings.
//! All public coordinates are physical UTF-16 units of the original body.
use super::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum JtdAlignment {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum JtdLineSpacing {
    #[default]
    Inherit,
    FixedMm100(u16),
    Permille(u16),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum JtdAfterSpace {
    #[default]
    Inherit,
    Mm100(u16),
    Permille(u16),
}

/// Supported class-10 row items. First and continuing positions are
/// independent offsets from the text margin, not relative to one another.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JtdParagraphFormat {
    pub alignment: JtdAlignment,
    pub line: JtdLineSpacing,
    pub after: JtdAfterSpace,
    pub first_mm100: i16,
    pub continuing_mm100: u16,
}

pub(super) fn words(dst: &mut Vec<u8>, src: &[u16]) {
    dst.extend(src.iter().copied().flat_map(u16::to_be_bytes));
}

pub(super) fn row(items: &[u16]) -> Result<Vec<u8>> {
    let n = u16::try_from(items.len() + 10).map_err(|_| invalid())?;
    let mut dst = Vec::with_capacity(usize::from(n) * 2);
    words(&mut dst, &[28, 16, n, 0]);
    words(&mut dst, items);
    words(&mut dst, &[0xffff, 0, n, 0, 16, 31]);
    Ok(dst)
}

impl JtdParagraphFormat {
    pub(super) fn items(self) -> Result<Vec<u16>> {
        let mut items = Vec::new();
        match self.line {
            JtdLineSpacing::Inherit => {}
            JtdLineSpacing::FixedMm100(n @ 100..=5000) => items.extend([0x20, 4, 8, n, 8, n]),
            JtdLineSpacing::Permille(n @ 100..=5000) => items.extend([0x20, 4, 9, n, 9, n]),
            _ => return Err(invalid()),
        }
        match self.after {
            JtdAfterSpace::Inherit => {}
            JtdAfterSpace::Mm100(n @ 0..=5000) => {
                items.extend([0x22, 2, 0x8000, 0, 0x23, 2, 0x8000, n])
            }
            JtdAfterSpace::Permille(n @ 0..=2000) => items.extend([0x22, 2, 0, 0, 0x23, 2, 0, n]),
            _ => return Err(invalid()),
        }
        match self.alignment {
            JtdAlignment::Left => {}
            JtdAlignment::Center => items.extend([0x24, 1, 1]),
            JtdAlignment::Right => items.extend([0x24, 1, 2]),
        }
        if self.continuing_mm100 > 10000 || !(-5000..=10000).contains(&self.first_mm100) {
            return Err(invalid());
        }
        if self.continuing_mm100 != 0
            || self.first_mm100 != 0
            || self.after != JtdAfterSpace::Inherit
        {
            items.extend([
                0x26,
                5,
                1,
                self.continuing_mm100,
                0,
                self.first_mm100 as u16,
                0,
            ]);
        }
        Ok(items)
    }
    fn bytes(self) -> Result<Vec<u8>> {
        let items = self.items()?;
        if items.is_empty() {
            Ok(vec![])
        } else {
            row(&items)
        }
    }

    /// Strictly bounded observed item shapes. Unknown tags, duplicates, rule
    /// geometry, nonzero right margins and inconsistent pairs are excluded.
    pub fn from_record(w: &[u16]) -> Option<Self> {
        let n = u16::try_from(w.len()).ok()?;
        if w.len() <= 10
            || w[..4] != [28, 16, n, 0]
            || w[w.len() - 6..] != [0xffff, 0, n, 0, 16, 31]
        {
            return None;
        }
        let mut items = &w[4..w.len() - 6];
        let mut result = Self::default();
        let mut last = 0;
        let mut before = None;
        while let [tag, len, rest @ ..] = items {
            if *tag <= last {
                return None;
            }
            last = *tag;
            let (values, next) = rest.split_at_checked(usize::from(*len))?;
            match (*tag, values) {
                (0x20, [mode @ (8 | 9), n @ 100..=5000, m, v]) if mode == m && n == v => {
                    result.line = if *mode == 8 {
                        JtdLineSpacing::FixedMm100(*n)
                    } else {
                        JtdLineSpacing::Permille(*n)
                    };
                }
                (0x22, [m @ (0 | 0x8000), 0]) => before = Some(*m),
                (0x23, [m, n]) if before.take() == Some(*m) => {
                    result.after = match *m {
                        0 if *n <= 2000 => JtdAfterSpace::Permille(*n),
                        0x8000 if *n <= 5000 => JtdAfterSpace::Mm100(*n),
                        _ => return None,
                    };
                }
                (0x24, [a]) => {
                    result.alignment = match a {
                        0 => JtdAlignment::Left,
                        1 => JtdAlignment::Center,
                        2 => JtdAlignment::Right,
                        _ => return None,
                    }
                }
                (0x26, [1, c @ 0..=10000, 0, f, 0]) if (-5000..=10000).contains(&(*f as i16)) => {
                    result.first_mm100 = *f as i16;
                    result.continuing_mm100 = *c;
                }
                _ => return None,
            }
            items = next;
        }
        (items.is_empty() && before.is_none()).then_some(result)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JtdReading<'a> {
    pub text: &'a str,
    pub below: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JtdControlEdit<'a> {
    /// Toggle a literal LF and a single source form feed at the same unit.
    PageBreak { unit_start: usize, enabled: bool },
    /// Group a pair of ASCII digits in a vertical column, or unwrap a validated
    /// group. The offset addresses the text, excluding the record prefix.
    Tatechuyoko {
        unit_start: usize,
        expected: &'a str,
        enabled: bool,
    },
    /// Start of the first data (not rule) header of a checked grid row.
    TableRow {
        unit_start: usize,
        format: JtdParagraphFormat,
    },
    /// Start of a literal paragraph, including its existing row record if any.
    Paragraph {
        unit_start: usize,
        format: JtdParagraphFormat,
    },
    /// Start of the base characters, excluding the surrounding records.
    /// A missing previous reading wraps an ordinary run. A missing new one
    /// removes only the exact previously checked pair.
    Ruby {
        unit_start: usize,
        expected: &'a str,
        previous: Option<JtdReading<'a>>,
        reading: Option<JtdReading<'a>>,
    },
}

const DIGIT_PREFIX: [u16; 32] = [
    28, 0, 12, 0, 0x47, 0, 5, 0x210, 12, 0, 0, 31, 28, 1, 7, 0, 0, 1, 29, 6, 30, 5, 0, 1, 31, 28,
    1, 7, 0, 1, 0x101, 29,
];
const DIGIT_SUFFIX: [u16; 5] = [30, 5, 0, 1, 31];

fn digit_value(data: &[u8], at: usize, text: &str) -> bool {
    if text.len() != 2
        || !text.bytes().all(|v| v.is_ascii_digit())
        || at < 16 + DIGIT_PREFIX.len()
        || at > data.len() / 2
    {
        return false;
    }
    let start = 2 * (at - DIGIT_PREFIX.len());
    let end = 2 * (at + text.len());
    data.get(start..2 * at).is_some_and(|s| {
        s.iter()
            .copied()
            .eq(DIGIT_PREFIX.into_iter().flat_map(u16::to_be_bytes))
    }) && data
        .get(end..end + 2 * DIGIT_SUFFIX.len())
        .is_some_and(|s| {
            s.iter()
                .copied()
                .eq(DIGIT_SUFFIX.into_iter().flat_map(u16::to_be_bytes))
        })
}

fn ruby_start() -> Vec<u8> {
    let mut dst = vec![];
    words(&mut dst, &[28, 0, 12, 0, 5, 0, 0x205, 0x200, 12, 0, 0, 31]);
    words(&mut dst, &[28, 1, 7, 0, 0, 3, 29]);
    dst
}

fn ruby_end(r: JtdReading<'_>, limit: usize) -> Result<Vec<u8>> {
    if !inline(r.text) {
        return Err(invalid());
    }
    check_limit(r.text.len().saturating_mul(2), limit)?;
    let mut dst = vec![];
    words(
        &mut dst,
        &[
            30,
            5,
            0,
            1,
            31,
            28,
            1,
            7,
            0,
            1,
            if r.below { 0x882 } else { 0x82 },
            29,
        ],
    );
    dst.extend(encoded(r.text));
    words(&mut dst, &[30, 5, 0, 1, 31]);
    Ok(dst)
}
fn inline(s: &str) -> bool {
    !s.is_empty() && literal(s) && !s.chars().any(char::is_control)
}

pub(super) struct Piece {
    pub range: Range<usize>,
    pub payload: Vec<u8>,
}

fn current_row(raw: &[u8]) -> Result<usize> {
    if !raw.starts_with(&[0, 28, 0, 16]) {
        return Ok(0);
    }
    let bytes = raw.get(4..6).ok_or_else(invalid)?;
    let n = usize::from(u16::from_be_bytes([bytes[0], bytes[1]]));
    let w = raw
        .get(..2 * n)
        .ok_or_else(invalid)?
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_be_bytes)
        .collect::<Vec<_>>();
    JtdParagraphFormat::from_record(&w)
        .ok_or(Error::Unsupported("unrecognized paragraph attributes"))?;
    Ok(n)
}

pub fn rewrite_document_controls(
    data: &[u8],
    edits: &[JtdControlEdit<'_>],
    limit: usize,
) -> Result<RewrittenDocumentText> {
    check_limit(data.len(), limit)?;
    let (_, parts) = storage::parts(data)?;
    let [part] = parts.as_slice() else {
        return Err(invalid());
    };
    let end = part.start + part.units;
    if part.start != 16 || edits.is_empty() || edits.len() > part.units.saturating_mul(2) + 1 {
        return Err(invalid());
    }
    let map = map_document_text(data);
    let grids = if map.records().iter().any(|r| r.class() == 48)
        && edits.iter().any(|e| {
            matches!(
                e,
                JtdControlEdit::PageBreak { .. }
                    | JtdControlEdit::Paragraph { .. }
                    | JtdControlEdit::TableRow { .. }
            )
        }) {
        read_table_sources(data).ok_or_else(invalid)?
    } else {
        Vec::new()
    };
    let inside_grid = |at| {
        let idx = grids.partition_point(|g| g.units.end <= at);
        grids.get(idx).is_some_and(|g| g.units.contains(&at))
    };
    // A value of 10, 12 or 14 inside a length, attribute or inline cache
    // is not a paragraph boundary. Only the body map can establish one.
    let row_start = |at: usize| {
        if inside_grid(at) {
            return false;
        }
        if at == part.start {
            return true;
        }
        let entries = map.entries();
        let k = entries.partition_point(|e| e.unit_end() < at);
        entries.get(k).is_some_and(|e| {
            e.unit_start() < at
                && match e.kind() {
                    DocumentTextMapKind::TextRun => data[2 * at - 2..2 * at] == [0, 10],
                    DocumentTextMapKind::ControlBoundary => {
                        e.unit_end() == at && matches!(e.code(), Some(12 | 14))
                    }
                    _ => false,
                }
        })
    };
    let mut pieces = vec![];
    let mut paragraphs = std::collections::BTreeSet::new();
    let mut ruby_until = part.start;
    let mut digits = std::collections::BTreeSet::new();
    let mut size = 0usize;
    for &edit in edits {
        match edit {
            JtdControlEdit::PageBreak {
                unit_start: i,
                enabled,
            } => {
                if !(part.start..end).contains(&i)
                    || inside_grid(i)
                    || data[i * 2..i * 2 + 2] != [0, if enabled { 10 } else { 12 }]
                {
                    return Err(invalid());
                }
                let entries = map.entries();
                let k = entries.partition_point(|e| e.unit_end() <= i);
                if entries.get(k).is_none_or(|e| {
                    e.unit_start() > i
                        || if enabled {
                            e.kind() != DocumentTextMapKind::TextRun
                        } else {
                            e.kind() != DocumentTextMapKind::ControlBoundary
                        }
                }) {
                    return Err(invalid());
                }
                pieces.push(Piece {
                    range: i..i + 1,
                    payload: vec![0, if enabled { 12 } else { 10 }],
                });
            }
            JtdControlEdit::TableRow {
                unit_start: i,
                format,
            } => {
                if !paragraphs.insert(i) {
                    return Err(invalid());
                }
                let cut = tables::replace_row_header(data, &grids, i, format)?;
                size = size.saturating_add(cut.payload.len());
                pieces.push(cut);
            }
            JtdControlEdit::Paragraph {
                unit_start: i,
                format,
            } => {
                if !(part.start..=end).contains(&i) || !row_start(i) || !paragraphs.insert(i) {
                    return Err(invalid());
                }
                let n = current_row(&data[2 * i..end * 2])?;
                let payload = format.bytes()?;
                size = size.saturating_add(payload.len());
                pieces.push(Piece {
                    range: i..i + n,
                    payload,
                });
            }
            JtdControlEdit::Tatechuyoko {
                unit_start: i,
                expected,
                enabled,
            } => {
                let j = i.checked_add(expected.len()).ok_or_else(invalid)?;
                if i < part.start
                    || j > end
                    || expected.len() != 2
                    || !expected.bytes().all(|x| x.is_ascii_digit())
                    || !data[2 * i..2 * j].iter().copied().eq(encoded(expected))
                    || (i..j).any(|v| !digits.insert(v))
                {
                    return Err(invalid());
                }
                if enabled {
                    if !editable(&map, &(i..j), "") {
                        return Err(invalid());
                    }
                    let mut prefix = vec![];
                    let mut suffix = vec![];
                    words(&mut prefix, &DIGIT_PREFIX);
                    words(&mut suffix, &DIGIT_SUFFIX);
                    size = size.saturating_add(prefix.len() + suffix.len());
                    pieces.push(Piece {
                        range: i..i,
                        payload: prefix,
                    });
                    pieces.push(Piece {
                        range: j..j,
                        payload: suffix,
                    });
                } else {
                    let k = map.entries().partition_point(|e| e.unit_end() <= i);
                    if !digit_value(data, i, expected)
                        || j + DIGIT_SUFFIX.len() > end
                        || map.entries().get(k).is_none_or(|e| {
                            e.kind() != DocumentTextMapKind::SkippedInlineText
                                || e.unit_start() + 1 != i
                                || e.text() != expected
                        })
                    {
                        return Err(invalid());
                    }
                    pieces.push(Piece {
                        range: i - DIGIT_PREFIX.len()..i,
                        payload: vec![],
                    });
                    pieces.push(Piece {
                        range: j..j + DIGIT_SUFFIX.len(),
                        payload: vec![],
                    });
                }
            }
            JtdControlEdit::Ruby {
                unit_start: i,
                expected,
                previous,
                reading,
            } => {
                let j = i
                    .checked_add(expected.encode_utf16().count())
                    .ok_or_else(invalid)?;
                if i < ruby_until
                    || j > end
                    || !inline(expected)
                    || !data[i * 2..j * 2].iter().copied().eq(encoded(expected))
                    || previous == reading
                {
                    return Err(invalid());
                }
                let mut start = i;
                let mut stop = j;
                if let Some(old) = previous {
                    let a = ruby_start();
                    let b = ruby_end(old, limit)?;
                    start = i.checked_sub(a.len() / 2).ok_or_else(invalid)?;
                    stop = j + b.len() / 2;
                    if start < ruby_until
                        || stop > end
                        || data[start * 2..i * 2] != a
                        || data[j * 2..stop * 2] != b
                    {
                        return Err(invalid());
                    }
                } else if !editable(&map, &(i..j), "") {
                    return Err(Error::Unsupported("ruby requires one literal text run"));
                }
                ruby_until = stop;
                if previous.is_none() || reading.is_none() {
                    pieces.push(Piece {
                        range: start..i,
                        payload: if reading.is_some() {
                            ruby_start()
                        } else {
                            vec![]
                        },
                    });
                }
                let payload = reading
                    .map(|r| ruby_end(r, limit))
                    .transpose()?
                    .unwrap_or_default();
                size = size.saturating_add(payload.len() + 38);
                pieces.push(Piece {
                    range: j..stop,
                    payload,
                });
            }
        }
        check_limit(size, limit)?;
    }
    let result = splice(data, pieces, limit)?;
    let after = map_document_text(result.bytes());
    let visible = |m: &DocumentTextMap, stream: &[u8]| {
        m.entries()
            .iter()
            .filter_map(|e| match e.kind() {
                DocumentTextMapKind::TextRun | DocumentTextMapKind::InlineText => Some(e.text()),
                DocumentTextMapKind::SkippedInlineText
                    if digit_value(stream, e.unit_start() + 1, e.text()) =>
                {
                    Some(e.text())
                }
                DocumentTextMapKind::ControlBoundary if e.code() == Some(12) => Some("\n"),
                _ => None,
            })
            .collect::<String>()
    };
    if visible(&map, data) != visible(&after, result.bytes()) {
        return Err(Error::InvalidData(
            "control edit changed visible text".into(),
        ));
    }
    Ok(result)
}

pub(super) fn splice(
    data: &[u8],
    mut pieces: Vec<Piece>,
    limit: usize,
) -> Result<RewrittenDocumentText> {
    check_limit(data.len(), limit)?;
    let (storage, parts) = storage::parts(data)?;
    let [part] = parts.as_slice() else {
        return Err(Error::Unsupported("controls require a named body"));
    };
    if part.start != 16 || matches!(storage, storage::Storage::Indexed(..)) {
        return Err(invalid());
    }
    let map = map_document_text(data);
    if !map.has_linear_source_order() {
        return Err(invalid());
    }
    let mut cursor = part.start;
    let end = part.start + part.units;
    let mut shifts = Vec::new();
    let mut payload = Vec::new();
    pieces.sort_by_key(|p| (p.range.start, p.range.end));
    for Piece {
        range,
        payload: insert,
    } in pieces
    {
        if range.start < cursor
            || range.end < range.start
            || range.end > end
            || insert.len() % 2 != 0
            || !is_boundary(data, range.start)
            || (range.end < end && !is_boundary(data, range.end))
        {
            return Err(invalid());
        }
        if data[2 * range.start..2 * range.end] == insert {
            continue;
        }
        check_limit(
            payload
                .len()
                .saturating_add(2 * (range.start - cursor))
                .saturating_add(insert.len()),
            limit,
        )?;
        payload.extend(&data[2 * cursor..2 * range.start]);
        let dst = payload.len() / 2;
        payload.extend(insert);
        shifts.push(Shift {
            old: range.start - part.start..range.end - part.start,
            new: dst..payload.len() / 2,
        });
        cursor = range.end;
    }
    check_limit(payload.len().saturating_add(2 * (end - cursor)), limit)?;
    payload.extend(&data[2 * cursor..2 * end]);
    let new_units = payload.len() / 2;
    let tail = styles::rewrite_controls(part.styles, part.units, &payload, &shifts)?;
    check_limit(payload.len().saturating_add(tail.len()), limit)?;
    payload.extend(tail);
    let bytes = storage::pack(storage, &parts, vec![(new_units, payload)], limit)?;
    let (_, check) = storage::parts(&bytes)?;
    let after = map_document_text(&bytes);
    if check.len() != 1 || check[0].units != new_units || !after.has_linear_source_order() {
        return Err(invalid());
    }
    Ok(RewrittenDocumentText {
        bytes,
        old_units: part.units,
        new_units,
        visible_units: Some((visible_units(&map), visible_units(&after))),
        surrogate_interiors: vec![],
        shifts,
        removed_breaks: vec![],
        new_breaks: vec![],
    })
}

/// The inline cache is inseparable from the parent frame record. This is a
/// low-level stream operation. The model verifies the matching frame and file.
#[derive(Debug, Clone, Copy)]
pub struct JtdPictureMarker {
    pub unit_start: usize,
    pub id: u16,
    pub previous_floating: Option<bool>,
    pub floating: bool,
}
fn marker(id: u16, floating: bool) -> Vec<u8> {
    let (kind, context) = if floating {
        (0x507, 0x12)
    } else {
        (0x107, 0x10)
    };
    let mut dst = Vec::new();
    words(
        &mut dst,
        &[
            28, 0, 14, 0, 0x30, 0xffff, kind, context, id, 0, 14, 0, 0, 31, 28, 1, 7, 0, 0, 1, 29,
            2, 30, 5, 0, 1, 31,
        ],
    );
    dst
}
pub fn rewrite_picture_markers(
    data: &[u8],
    anchors: &[JtdPictureMarker],
    limit: usize,
) -> Result<RewrittenDocumentText> {
    check_limit(data.len(), limit)?;
    let (_, parts) = storage::parts(data)?;
    let [part] = parts.as_slice() else {
        return Err(invalid());
    };
    if anchors.is_empty() || anchors.len() > 256 {
        return Err(invalid());
    }
    let map = map_document_text(data);
    let mut ids = std::collections::BTreeSet::new();
    let end = part.start + part.units;
    let mut pieces = Vec::new();
    let mut previous = None;
    for &a in anchors {
        let i = a.unit_start;
        if i < part.start || i > end || !ids.insert(a.id) || previous.is_some_and(|p| p > i) {
            return Err(invalid());
        }
        let stop = if let Some(was) = a.previous_floating {
            let old = marker(a.id, was);
            if data.get(i * 2..i * 2 + old.len()) != Some(&old)
                || !map
                    .records()
                    .iter()
                    .any(|r| r.source_span().unit_start() == i && r.class() == 0)
            {
                return Err(invalid());
            }
            i + old.len() / 2
        } else {
            if i != end
                && !editable(&map, &(i..i), "")
                && !map
                    .records()
                    .iter()
                    .any(|r| r.source_span().unit_start() == i)
            {
                return Err(invalid());
            }
            i
        };
        // Each anchor must identify a different gap. An existing marker
        // consumes its entire range.
        previous = Some(stop.max(i + 1));
        pieces.push(Piece {
            range: i..stop,
            payload: marker(a.id, a.floating),
        });
    }
    splice(data, pieces, limit)
}
