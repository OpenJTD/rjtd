use super::*;

/// Shared scanner for plain text, source mapping and record inventory. The
/// sinks receive physical UTF-16 offsets even for a segmented logical body.
pub(super) fn scan(
    data: &[u8],
    range: Option<std::ops::Range<usize>>,
    mut emit: impl FnMut(usize, usize, DocumentTextElement),
    mut record: impl FnMut(DocumentTextRecord),
) {
    if range.is_none()
        && let Some(body) = IndexedBody::read(data)
    {
        // Read lookbehind, lookahead and frame footers in logical order.
        // A record that straddles storage blocks has no single physical
        // span. Preserve its opener and opaque bytes without inventing one.
        scan_range(
            &body.bytes,
            Some(0..body.bytes.len() / 2),
            &body.ends,
            |start, end, element| {
                let (offset, limit) = body.location(start);
                debug_assert!(end <= limit);
                emit(offset + start, offset + end, element);
            },
            |frame| {
                let span = frame.source_span();
                let (offset, limit) = body.location(span.unit_start());
                if span.unit_end() <= limit
                    && let Some(physical) =
                        DocumentTextRecord::in_content(data, offset + span.unit_start())
                {
                    record(physical);
                }
            },
        );
        return;
    }
    scan_range(data, range, &[], emit, record);
}

struct IndexedBody {
    bytes: Vec<u8>,
    ends: Vec<usize>,
    offsets: Vec<usize>,
}

impl IndexedBody {
    fn read(data: &[u8]) -> Option<Self> {
        let spans = document_text_qlst_spans(data)?;
        let mut body = Self {
            bytes: Vec::new(),
            ends: Vec::new(),
            offsets: Vec::new(),
        };
        for span in spans {
            body.offsets
                .push(span.unit_start().checked_sub(body.bytes.len() / 2)?);
            body.bytes
                .extend_from_slice(&data[span.byte_start()..span.byte_end()]);
            body.ends.push(body.bytes.len() / 2);
        }
        // A scalar or a delimited inline value requires a single source
        // span. Validate before sending anything to either sink. Seams in
        // the metadata *around* a ruby value do not split the value.
        for &end in body.ends.iter().take(body.ends.len() - 1) {
            let word = |i| u16::from_be_bytes([body.bytes[2 * i], body.bytes[2 * i + 1]]);
            if (0xd800..=0xdbff).contains(&word(end - 1)) && (0xdc00..=0xdfff).contains(&word(end))
            {
                return None;
            }
        }
        let mut valid = true;
        scan_range(
            &body.bytes,
            Some(0..body.bytes.len() / 2),
            &[],
            |start, end, element| {
                if matches!(
                    element,
                    DocumentTextElement::InlineText(_) | DocumentTextElement::SkippedInlineText(_)
                ) && body.location(start).1 < end
                {
                    valid = false;
                }
            },
            |_| {},
        );
        valid.then_some(body)
    }

    fn location(&self, logical: usize) -> (usize, usize) {
        let part = self.ends.partition_point(|&end| end <= logical);
        (self.offsets[part], self.ends[part])
    }
}

fn scan_range(
    data: &[u8],
    range: Option<std::ops::Range<usize>>,
    ends: &[usize],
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
        let limit = ends
            .get(ends.partition_point(|&end| end <= i))
            .copied()
            .unwrap_or(units.len());
        while let Some(ch) = text_scalar_at(&units[..limit], i) {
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
