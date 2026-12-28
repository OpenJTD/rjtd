//! Bounded field caches. Keep the displayed label and its character styles
//! in place. Only an exactly recognized envelope may be removed or replaced.
use super::{
    controls::{Piece, splice, words},
    *,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JtdField<'a> {
    Hyperlink(&'a str),
    PageNumber,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JtdFieldEdit<'a> {
    /// First UTF-16 unit of the displayed label, not the record header.
    pub unit_start: usize,
    pub expected: &'a str,
    pub previous: Option<JtdField<'a>>,
    pub field: Option<JtdField<'a>>,
}
const CLOSE: [u16; 5] = [30, 5, 0, 1, 31];

fn pieces(field: Option<JtdField<'_>>) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut open = Vec::new();
    let mut close = Vec::new();
    let Some(field) = field else {
        return Ok((open, close));
    };
    let argument = match field {
        JtdField::Hyperlink(target) => {
            let (scheme, rest) = target.split_once("://").ok_or_else(invalid)?;
            let host = rest.split(['/', '?', '#']).next().ok_or_else(invalid)?;
            if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
                || !host.chars().any(char::is_alphanumeric)
                || host.contains('@')
                || target.len() > 2048
                || !literal(target)
                || target
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace() || "<>\"\\`".contains(c))
            {
                return Err(invalid());
            }
            words(&mut open, &[28, 0, 12, 0, 0x48, 0, 805, 1, 12, 0, 0, 31]);
            target
        }
        JtdField::PageNumber => {
            words(
                &mut open,
                &[28, 0, 15, 0, 0x35, 50, 1165, 0x90, 0, 0, 0, 15, 0, 0, 31],
            );
            "PAGENUMBER"
        }
    };
    words(&mut open, &[28, 1, 7, 0, 0, 1, 29]);
    words(&mut close, &CLOSE);
    words(&mut close, &[28, 1, 7, 0, 1, 0, 29]);
    close.extend(encoded(argument));
    words(&mut close, &CLOSE);
    if matches!(field, JtdField::Hyperlink(_)) {
        words(&mut close, &[28, 1, 7, 0, 2, 0, 29]);
        words(&mut close, &CLOSE);
    }
    Ok((open, close))
}

pub fn rewrite_field_caches(
    data: &[u8],
    edits: &[JtdFieldEdit<'_>],
    limit: usize,
) -> Result<RewrittenDocumentText> {
    check_limit(data.len(), limit)?;
    if edits.is_empty() || edits.len() > 4096 {
        return Err(invalid());
    }
    let map = map_document_text(data);
    let mut through = 16;
    let mut size = 0usize;
    let mut result = Vec::new();
    for edit in edits {
        let s = edit.expected;
        if s.is_empty()
            || s.len() > limit
            || !literal(s)
            || s.chars().any(char::is_control)
            || edit.field.is_none() && edit.previous.is_none()
        {
            return Err(invalid());
        }
        let i = edit.unit_start;
        let j = i
            .checked_add(s.encode_utf16().count())
            .ok_or_else(invalid)?;
        let (left, right) = pieces(edit.previous)?;
        let a = i.checked_sub(left.len() / 2).ok_or_else(invalid)?;
        let b = j.checked_add(right.len() / 2).ok_or_else(invalid)?;
        if a < through
            || b > data.len() / 2
            || !data[i * 2..j * 2].iter().copied().eq(encoded(s))
            || data[a * 2..i * 2] != left
            || data[j * 2..b * 2] != right
        {
            return Err(invalid());
        }
        if edit.previous.is_none() {
            if !editable(&map, &(i..j), "") {
                return Err(invalid());
            }
        } else if !map
            .records()
            .iter()
            .any(|r| r.source_span().unit_start() == a && r.class() == 0)
        {
            return Err(invalid());
        }
        let (open, close) = pieces(edit.field)?;
        size = size.saturating_add(open.len() + close.len());
        check_limit(size, limit)?;
        result.push(Piece {
            range: a..i,
            payload: open,
        });
        result.push(Piece {
            range: j..b,
            payload: close,
        });
        through = b;
    }
    splice(data, result, limit)
}
