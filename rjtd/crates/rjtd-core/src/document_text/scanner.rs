use super::*;

/// Shared scanner for plain text, source mapping and record inventory. Indices
/// passed to the sinks are absolute UTF-16 word offsets. The local slice keeps
/// inline lookbehind and lookahead inside the same content segment.
pub(super) fn scan(
    data: &[u8],
    range: Option<std::ops::Range<usize>>,
    mut emit: impl FnMut(usize, usize, DocumentTextElement),
    mut record: impl FnMut(DocumentTextRecord),
) {
    if range.is_none()
        && let Some(spans) = document_text_qlst_spans(data)
        && plain_text_seams(data, &spans)
    {
        for span in spans {
            scan_range(
                data,
                Some(span.unit_start()..span.unit_end()),
                &mut emit,
                &mut record,
            );
        }
        return;
    }
    scan_range(data, range, emit, record);
}

// The current map can represent two adjacent text runs at distinct source
// offsets. A split frame, cache or scalar cannot be represented by one span.
// Require every seam to be inside visible text in a single bounded traversal.
pub(super) fn plain_text_seams(data: &[u8], spans: &[DocumentTextSourceSpan]) -> bool {
    // Cheaply rule out seams touching controls before allocating a joined
    // validation buffer. Most segmented records in the corpus split here.
    if spans.windows(2).any(|pair| {
        let end = pair[0].byte_end();
        let start = pair[1].byte_start();
        [end - 2, start]
            .iter()
            .any(|&i| is_control_boundary(u16::from_be_bytes([data[i], data[i + 1]])))
    }) {
        return false;
    }
    let mut logical = Vec::new();
    let mut seams = Vec::new();
    for span in spans {
        if !logical.is_empty() {
            seams.push(logical.len() / 2);
        }
        logical.extend_from_slice(&data[span.byte_start()..span.byte_end()]);
    }
    let mut next = 0;
    scan_range(
        &logical,
        Some(0..logical.len() / 2),
        |start, end, element| {
            if !matches!(element, DocumentTextElement::TextRun(_)) {
                return;
            }
            while let Some(&at) = seams.get(next) {
                if !(start < at && at < end)
                    || (0xdc00..=0xdfff)
                        .contains(&u16::from_be_bytes([logical[at * 2], logical[at * 2 + 1]]))
                {
                    break;
                }
                next += 1;
            }
        },
        |_| {},
    );
    next == seams.len()
}

fn scan_range(
    data: &[u8],
    range: Option<std::ops::Range<usize>>,
    mut emit: impl FnMut(usize, usize, DocumentTextElement),
    mut record: impl FnMut(DocumentTextRecord),
) {
    let named = range.is_some();
    let extent = range.unwrap_or(0..data.len() / 2);
    let base = extent.start;
    let data = &data[..extent.end * 2];
    let units = data[base * 2..]
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_be_bytes)
        .collect::<Vec<_>>();
    let mut reading_text = named;
    let mut i = 0;
    while i < units.len() {
        let start = i;
        let code = units[i];
        // The footer, not a marker embedded in a field, resumes visible text.
        // Leave the historical single-word map control intact. A header before
        // the first text marker belongs to the inventory without a fake control.
        if code == 0x001c
            && let Some(frame) = DocumentTextRecord::in_content(data, base + i)
        {
            record(frame);
            if reading_text {
                emit(base + i, base + i + 1, control(code));
            }
            i = frame.source_span().unit_end() - base;
            reading_text = true;
            continue;
        }
        if code == TEXT_RUN_MARKER {
            reading_text = true;
            i += 1;
            continue;
        }
        if code == INLINE_TEXT_START {
            reading_text = false;
            let (element, next) = if let Some(selector) = inline_text_selector(&units, i) {
                read_inline_segment(&units, i, selector)
            } else if let Some((segment, end)) = read_skipped_inline_segment(&units, i) {
                (DocumentTextElement::SkippedInlineText(segment), end)
            } else {
                (control(code), i + 1)
            };
            emit(base + i, base + next, element);
            i = next;
            continue;
        }
        if !reading_text {
            i += 1;
            continue;
        }
        let mut run = String::new();
        while let Some(ch) = text_scalar_at(&units, i) {
            run.push(ch);
            i += ch.len_utf16();
        }
        if i > start {
            emit(base + start, base + i, DocumentTextElement::TextRun(run));
        } else {
            emit(base + i, base + i + 1, control(code));
            // In bounded text, both a page break and the standalone 0010
            // at a physical line end can be followed directly by more text.
            // Framed class 0010 was handled above and remains opaque here.
            reading_text = code == TEXT_ROW_DELIMITER || (named && matches!(code, 0x000c | 0x0010));
            i += 1;
        }
    }
}

fn control(code: u16) -> DocumentTextElement {
    DocumentTextElement::ControlBoundary(DocumentTextControl::new(code))
}

fn read_inline_segment(units: &[u16], start: usize, selector: u16) -> (DocumentTextElement, usize) {
    let mut index = start + 1;
    let mut text = String::new();
    while index < units.len() {
        if units[index] == INLINE_TEXT_END {
            index += 1;
            break;
        }
        if let Some(character) = text_scalar_at(units, index) {
            text.push(character);
            index += character.len_utf16();
        } else {
            index += 1;
        }
    }
    (
        DocumentTextElement::InlineText(InlineTextSegment::new(selector, text)),
        index,
    )
}

fn is_control_boundary(code: u16) -> bool {
    (code < 0x20 && !matches!(code, 0x09 | 0x0a | 0x0d)) || (0x7f..=0x9f).contains(&code)
}

fn text_scalar_at(units: &[u16], index: usize) -> Option<char> {
    let code = *units.get(index)?;
    if is_control_boundary(code) || code == 0xffff {
        return None;
    }
    char::decode_utf16(units[index..].iter().copied())
        .next()?
        .ok()
}

fn inline_text_selector(units: &[u16], index: usize) -> Option<u16> {
    if index < 6 {
        return None;
    }

    let context = &units[index - 6..index];
    if context[..5] != [0x001c, 0x0001, 0x0007, 0x0000, 0x0000] {
        return None;
    }
    match context[5] {
        0x0001 | 0x0003 | 0x0013 => Some(context[5]),
        // Base text of rubies that the samples align to the center (0x0009) or
        // the right (0x0011). It is read only when its annotation follows; a
        // read without this check is simpler and gave the same text in every
        // document checked.
        0x0009 if ruby_annotation_follows(units, index, &[0x0088, 0x0888]) => Some(context[5]),
        0x0011 if ruby_annotation_follows(units, index, &[0x0090, 0x0890]) => Some(context[5]),
        _ => None,
    }
}

/// Whether the inline segment whose `0x001d` is at `index` is followed by the
/// observed separator and the opener of one of `annotations`. The end of the
/// segment is searched for within the limit of skipped inline segments; its
/// length is not checked in any other way.
fn ruby_annotation_follows(units: &[u16], index: usize, annotations: &[u16]) -> bool {
    const SEPARATOR_AND_OPENER: [u16; 9] = [
        0x0005, 0x0000, 0x0001, 0x001f, 0x001c, 0x0001, 0x0007, 0x0000, 0x0001,
    ];
    let Some(end) = units[index..]
        .iter()
        .take(SKIPPED_INLINE_MAX_UNITS + 1)
        .position(|&unit| unit == INLINE_TEXT_END)
    else {
        return false;
    };
    units[index + end + 1..]
        .strip_prefix(&SEPARATOR_AND_OPENER)
        .is_some_and(|rest| {
            matches!(rest, [selector, INLINE_TEXT_START, ..] if annotations.contains(selector))
        })
}

fn read_skipped_inline_segment(
    units: &[u16],
    start: usize,
) -> Option<(SkippedInlineTextSegment, usize)> {
    if start >= units.len() || units[start] != INLINE_TEXT_START {
        return None;
    }

    let context_start = start.saturating_sub(6);
    let context = units[context_start..start].to_vec();
    let mut text = String::new();
    let mut index = start + 1;

    while index < units.len() {
        if index - start > SKIPPED_INLINE_MAX_UNITS {
            return None;
        }

        let code = units[index];
        if code == INLINE_TEXT_END {
            let raw_bytes = units_to_be_bytes(&units[context_start..=index]);
            return Some((
                SkippedInlineTextSegment::new(context, text, raw_bytes),
                index + 1,
            ));
        }

        if let Some(character) = text_scalar_at(units, index) {
            text.push(character);
            index += character.len_utf16() - 1;
        }
        index += 1;
    }

    None
}
