use super::*;
use crate::document_text::{DocumentTextStyleResolver, DocumentTextStyleTypedValue as Value};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum JtdScript {
    #[default]
    Normal,
    Superscript,
    Subscript,
}

/// Complete face state at a selection. Compound flags combine the observed
/// independent bits and are experimental until verified in a native editor.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct JtdFace {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub script: JtdScript,
}

impl JtdFace {
    pub fn flags(self) -> u32 {
        0x8000_0000
            | if self.bold { 0x0400_0000 } else { 0 }
            | if self.italic { 0x1000_0000 } else { 0 }
            | if self.underline { 0x10 } else { 0 }
            | match self.script {
                JtdScript::Normal => 0,
                JtdScript::Superscript => 0x0c00,
                JtdScript::Subscript => 0x0400,
            }
    }

    pub fn known_flags(flags: u32) -> bool {
        flags == 0 || flags & !0x1400_0c10 == 0x8000_0000 && flags & 0xc00 != 0x800
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JtdColor {
    Automatic,
    Rgb([u8; 3]),
}

/// Missing properties keep their previous values. A zero size restores
/// the document default. Font references are checked by the model.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct JtdCharacterProperties {
    pub face: Option<JtdFace>,
    pub size_mm100: Option<u16>,
    pub font_id: Option<u16>,
    pub color: Option<JtdColor>,
}

/// One observed source attribute. Faces replace each other. A font ID refers
/// to an existing /Font entry. No font is installed or embedded by this API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JtdCharacterStyle {
    Regular,
    Bold,
    Italic,
    Underline,
    FontSizeMm100(u16),
    FontId(u16),
    ColorRgb([u8; 3]),
    AutomaticColor,
    Properties(JtdCharacterProperties),
}

impl JtdCharacterStyle {
    // (property ID, value, default used to end the range).
    fn values(self) -> Result<Vec<(u8, Value, Value)>> {
        use JtdCharacterStyle::*;
        use Value::{U16, U32};
        Ok(match self {
            Regular | Bold | Italic | Underline => {
                let flags = match self {
                    Bold => 0x8400_0000,
                    Italic => 0x9000_0000,
                    Underline => 0x8000_0010,
                    _ => 0x8000_0000,
                };
                vec![
                    (13, U16(u16::from(self == Underline)), U16(0)),
                    (20, U32(flags), U32(0x8000_0000)),
                ]
            }
            FontSizeMm100(size @ 1..=0xfffc) => vec![(2, U16(size), U16(0))],
            Properties(p) => {
                let mut set = Vec::new();
                if let Some(n) = p.size_mm100 {
                    if n >= 0xfffd {
                        return Err(Error::Unsupported("invalid JTD size"));
                    }
                    set.push((2, U16(n), U16(0)));
                }
                if let Some(id) = p.font_id {
                    set.extend(FontId(id).values()?);
                }
                if let Some(face) = p.face {
                    let scale = if face.script == JtdScript::Normal {
                        0
                    } else {
                        50
                    };
                    for id in [4, 5] {
                        set.push((id, Value::U8(scale), Value::U8(0)));
                    }
                    set.push((13, U16(u16::from(face.underline)), U16(0)));
                    set.push((20, U32(face.flags()), U32(0x8000_0000)));
                }
                if let Some(c) = p.color {
                    set.extend(
                        match c {
                            JtdColor::Automatic => AutomaticColor,
                            JtdColor::Rgb(rgb) => ColorRgb(rgb),
                        }
                        .values()?,
                    );
                }
                if set.is_empty() {
                    return Err(Error::Unsupported("empty character property change"));
                }
                set
            }
            FontId(id) if id < 0xfffd => vec![(3, U16(id), U16(u16::MAX))],
            ColorRgb([r, g, b]) => vec![(15, U32(u32::from_le_bytes([r, g, b, 0])), U32(u32::MAX))],
            AutomaticColor => vec![(15, U32(u32::MAX), U32(u32::MAX))],
            _ => return Err(Error::Unsupported("invalid JTD size or font ID")),
        })
    }
}

/// Change one verified literal range in a named body. Restrict the write to
/// proven property widths and restore prior persistent state after the range.
pub fn restyle_document_text(
    data: &[u8],
    unit_start: usize,
    expected: &str,
    style: JtdCharacterStyle,
    limit: usize,
) -> Result<RewrittenDocumentText> {
    restyle_document_text_ranges(
        data,
        &[JtdCharacterEdit {
            unit_start,
            expected,
            style,
        }],
        limit,
    )
}

/// A literal range and a single supported property change in the original body.
#[derive(Debug, Clone, Copy)]
pub struct JtdCharacterEdit<'a> {
    pub unit_start: usize,
    pub expected: &'a str,
    pub style: JtdCharacterStyle,
}

/// Write sorted, non-overlapping ranges in one pass through the style section.
pub fn restyle_document_text_ranges(
    data: &[u8],
    edits: &[JtdCharacterEdit<'_>],
    limit: usize,
) -> Result<RewrittenDocumentText> {
    check_limit(data.len(), limit)?;
    if edits.is_empty() || edits.len() > data.len() / 2 {
        return Err(invalid());
    }
    let (profile, parts) = storage::parts(data)?;
    let [part] = parts.as_slice() else {
        return Err(Error::Unsupported("styling segmented text"));
    };
    if matches!(profile, storage::Storage::Indexed(..)) {
        return Err(Error::Unsupported("styling indexed text"));
    }
    let map = map_document_text(data);
    let mut runs = map
        .entries()
        .iter()
        .filter(|entry| entry.kind() == DocumentTextMapKind::TextRun || matches!(&entry.element,DocumentTextElement::InlineText(s) if s.ruby_annotation_selector().is_some()))
        .peekable();
    let mut previous = part.start;
    let mut changes = Vec::with_capacity(edits.len());
    for &JtdCharacterEdit {
        unit_start,
        expected,
        style,
    } in edits
    {
        let end = unit_start
            .checked_add(expected.encode_utf16().count())
            .ok_or_else(invalid)?;
        while runs
            .peek()
            .is_some_and(|entry| entry.unit_end() <= unit_start)
        {
            runs.next();
        }
        if expected.is_empty()
            || !literal(expected)
            || unit_start < previous
            || end > part.start + part.units
            || !data[unit_start * 2..end * 2]
                .iter()
                .copied()
                .eq(encoded(expected))
            || runs.peek().is_none_or(|entry| {
                let offset = usize::from(entry.kind() == DocumentTextMapKind::InlineText);
                entry.unit_start() + offset > unit_start || end + offset > entry.unit_end()
            })
        {
            return Err(invalid());
        }
        changes.push(styles::StyleChange {
            junction: false,
            range: unit_start - part.start..end - part.start,
            values: style.values()?,
        });
        previous = end;
    }
    finish_styles(data, &changes, limit)
}

pub(super) fn finish_styles(
    data: &[u8],
    changes: &[styles::StyleChange],
    limit: usize,
) -> Result<RewrittenDocumentText> {
    let (storage, parts) = storage::parts(data)?;
    let [part] = parts.as_slice() else {
        return Err(invalid());
    };
    if matches!(storage, storage::Storage::Indexed(..)) {
        return Err(invalid());
    }
    let tail = styles::restyle(part.styles, part.units, changes)?;
    let raw = &data[part.start * 2..(part.start + part.units) * 2];
    check_limit(raw.len().saturating_add(tail.len()), limit)?;
    let mut payload = raw.to_vec();
    payload.extend(tail);
    let bytes = storage::pack(storage, &parts, vec![(part.units, payload)], limit)?;
    let resolver = DocumentTextStyleResolver::from_document_text_bytes(&bytes);
    if resolver.truncated()
        || changes.iter().any(|change| {
            change.values.iter().any(|&(id, want, _)| {
                resolver.uniform_value_in_range(
                    part.start + change.range.start,
                    part.start + change.range.end,
                    id,
                ) != Some(want)
            })
        })
    {
        return Err(Error::InvalidData(
            "saved character style did not round trip".into(),
        ));
    }
    Ok(RewrittenDocumentText {
        bytes,
        old_units: part.units,
        new_units: part.units,
        visible_units: None,
        surrogate_interiors: vec![],
        shifts: vec![],
        removed_breaks: vec![],
        new_breaks: vec![],
    })
}
