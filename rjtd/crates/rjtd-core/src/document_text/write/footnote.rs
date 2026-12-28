//! Bounded single-note shape. The body marker and the note marker share the
//! literal *1. Links address the body record and the closing note delimiter.
use super::{
    controls::{Piece, splice, words},
    *,
};

const INLINE: [u16; 7] = [28, 1, 7, 0, 0, 1, 29];
const END: [u16; 5] = [30, 5, 0, 1, 31];

fn header(buf: &mut Vec<u8>, note: bool, id: u16) {
    let fields = if note {
        [15, 0, 0x0d87, 0x30]
    } else {
        [14, 0, 0x0187, 0x10]
    };
    words(buf, &[28, 0, 13, 0]);
    words(buf, &fields);
    words(buf, &[id, 13, 0, 0, 31]);
    words(buf, &INLINE);
}

/// Wrap the existing *1 without rewriting its characters or their styles.
pub fn bind_footnote_marker(data: &[u8], at: usize, limit: usize) -> Result<RewrittenDocumentText> {
    check_limit(data.len(), limit)?;
    let end = at.checked_add(2).ok_or_else(invalid)?;
    if at < 16
        || end > data.len() / 2
        || data[2 * at..2 * end] != [0, 42, 0, 49]
        || !editable(&map_document_text(data), &(at..end), "")
    {
        return Err(invalid());
    }
    let mut prefix = vec![];
    let mut suffix = vec![];
    header(&mut prefix, false, 0);
    words(&mut suffix, &END);
    splice(
        data,
        vec![
            Piece {
                range: at..at,
                payload: prefix,
            },
            Piece {
                range: end..end,
                payload: suffix,
            },
        ],
        limit,
    )
}

/// Build the one-entry auxiliary text and link. Multi-note offsets have
/// no confirmed stride and must not be inferred from this profile.
pub fn create_footnote_streams(at: usize, text: &str, limit: usize) -> Result<(Vec<u8>, Vec<u8>)> {
    if !literal(text)
        || text.trim().is_empty()
        || text.chars().any(char::is_control)
        || text.chars().count() > 512
    {
        return Err(invalid());
    }
    let offset = u32::try_from(at.checked_sub(16).ok_or_else(invalid)?).map_err(|_| invalid())?;
    let mut note = vec![];
    header(&mut note, true, 0);
    note.extend(encoded("*1"));
    words(&mut note, &END);
    let end_marker = (note.len() / 2 - 1) as u32;
    note.extend(encoded(text));
    words(&mut note, &[13]);
    header(&mut note, true, 0xffff);
    note.extend(encoded("Note"));
    words(&mut note, &END);
    let count = note.len() / 2;
    styles::push_run(&mut note, count)?;
    let note = storage::new_named(count, note, limit)?;
    let mut link = vec![];
    words(&mut link, &[1, 1, 0, 44, 1]);
    link.extend(end_marker.to_be_bytes());
    link.extend(u32::MAX.to_be_bytes());
    link.extend(offset.to_be_bytes());
    words(
        &mut link,
        &[
            0xffff, 0xffff, 0x100, 0xffff, 0xffff, 1, 0, 0, 0xffff, 0xffff, 0,
        ],
    );
    check_limit(note.len() + link.len(), limit)?;
    Ok((note, link))
}
