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
            let (element, next) = read_inline(&units, i, reading_text);
            reading_text = false;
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

fn inline_text(words: &[u16]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < words.len() {
        if let Some(ch) = text_scalar_at(words, i) {
            out.push(ch);
            i += ch.len_utf16();
        } else {
            i += 1;
        }
    }
    out
}

// End at the first framing word. A missing terminator cannot swallow the
// following record. Each search crosses at most one value, even for adjacent
// broken openers. The caller has already bounded the logical content.
fn inline_boundary(words: &[u16]) -> usize {
    words
        .iter()
        .position(|w| (0x1c..=0x1f).contains(w))
        .unwrap_or(words.len())
}

const INLINE_FOOTER: [u16; 4] = [5, 0, 1, TEXT_RUN_MARKER];

// Partial recovery is useful in plain text. It cannot establish a complete
// source-bound ruby if the decoder had to drop any part of either value.
fn intact_ruby_value(words: &[u16]) -> bool {
    !words.is_empty()
        && char::decode_utf16(words.iter().copied())
            .all(|c| c.is_ok_and(|ch| !ch.is_control() && ch != '\u{ffff}'))
}

fn ruby_reading(base: u16, after: &[u16]) -> Option<(u16, &[u16])> {
    let [0x1c, 1, 7, 0, 1, selector, INLINE_TEXT_START, rest @ ..] =
        after.strip_prefix(&INLINE_FOOTER)?
    else {
        return None;
    };
    match (base, *selector) {
        (1, 0x0080 | 0x0880)
        | (3, 0x0082 | 0x0882)
        | (9, 0x0088 | 0x0888)
        | (0x11, 0x0090 | 0x0890) => Some((*selector, rest)),
        _ => None,
    }
}

fn read_inline(units: &[u16], start: usize, in_text: bool) -> (DocumentTextElement, usize) {
    let context_start = start.saturating_sub(6);
    let context = &units[context_start..start];
    let framed = matches!(context, [0x1c, 1, 7, 0, _, _]);
    let tail = &units[start + 1..];
    let end = if framed {
        start + 1 + inline_boundary(tail)
    } else {
        // A bare 001d in visible text cannot borrow the next frame's end.
        // In opaque metadata even the length can be 001d. Keep the bounded
        // salvage rule there without treating its payload as a new frame.
        let prefix = &tail[..tail.len().min(SKIPPED_INLINE_MAX_UNITS)];
        let n = if in_text {
            inline_boundary(prefix)
        } else {
            prefix
                .iter()
                .position(|&w| w == INLINE_TEXT_END)
                .unwrap_or(prefix.len())
        };
        if prefix.get(n) != Some(&INLINE_TEXT_END) {
            return (control(INLINE_TEXT_START), start + 1);
        }
        start + 1 + n
    };
    let terminated = units.get(end) == Some(&INLINE_TEXT_END);
    let next = end + usize::from(terminated);
    let decode = || inline_text(&units[start + 1..end]);
    if let [0x1c, 1, 7, 0, 0, selector] = context {
        let reading = ruby_reading(*selector, &units[next..]);
        if matches!(*selector, 1 | 3 | 0x13) || reading.is_some() {
            let ruby_annotation = reading.and_then(|(selector, words)| {
                let stop = inline_boundary(words);
                (terminated
                    && words.get(stop) == Some(&INLINE_TEXT_END)
                    && words[stop + 1..].starts_with(&INLINE_FOOTER)
                    && intact_ruby_value(&units[start + 1..end])
                    && intact_ruby_value(&words[..stop]))
                .then_some(selector)
            });
            let segment = InlineTextSegment {
                selector: *selector,
                text: decode(),
                terminated,
                ruby_annotation,
            };
            return (DocumentTextElement::InlineText(segment), next);
        }
    }
    // Unframed fragments retain the short historical salvage limit. Longer
    // opaque values must have a complete class-1 opener and echoed footer.
    if terminated
        && (end - start <= SKIPPED_INLINE_MAX_UNITS
            || (framed && units[next..].starts_with(&INLINE_FOOTER)))
    {
        let segment = SkippedInlineTextSegment::new(
            context.to_vec(),
            decode(),
            units_to_be_bytes(&units[context_start..next]),
        );
        return (DocumentTextElement::SkippedInlineText(segment), next);
    }
    (control(INLINE_TEXT_START), start + 1)
}
