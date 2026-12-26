use crate::compressed_document::{
    decompress_just_compressed_document_with_budget, is_just_compressed_document,
};
use crate::container::read_cfb_stream;
use crate::{DecompressionBudget, Error, ParseLimits, Result};

mod row_headers;
mod style_runs;

use row_headers::row_header_record_end;

pub use row_headers::{
    DocumentTextRowHeaderFixedFields, DocumentTextRowHeaderPair,
    DocumentTextRowHeaderPairClassification, DocumentTextRowHeaderRecord,
    parse_document_text_row_headers,
};

pub use style_runs::{
    DocumentTextResolvedStyle, DocumentTextStyleDiagnostic, DocumentTextStyleDiagnosticKind,
    DocumentTextStyleEvent, DocumentTextStyleProperty, DocumentTextStylePropertyChangeEvent,
    DocumentTextStyleResolver, DocumentTextStyleRunEvent, DocumentTextStyleSection,
    DocumentTextStyleTypedValue, document_text_style_code_name, parse_document_text_style_section,
};

pub const DOCUMENT_TEXT_PATH: &str = "/DocumentText";
pub const COMPRESSED_DOCUMENT_PATH: &str = "/JSCompDocument";
pub const EMBEDDED_DOCUMENT_TEXT_PATH: &str = "/EmbeddedDocumentText";
const DOCUMENT_TEXT_MAGIC: &[u8; 8] = b"SsmgV.01";
const EMBEDDED_DOCUMENT_TEXT_MAX_SPAN: usize = 64 * 1024;
const TEXT_RUN_MARKER: u16 = 0x001f;
const INLINE_TEXT_START: u16 = 0x001d;
const INLINE_TEXT_END: u16 = 0x001e;
// 0x000e separates 0x001c/0x0030 table-cell records; reading_text stays true across it.
// 0x000a is a within-cell/intra-paragraph line break (see RFC 0009); treated as a plain
// text character ('\n') by is_control_boundary, which intentionally excludes 0x09/0x0a/0x0d.
const TEXT_ROW_DELIMITER: u16 = 0x000e;
const SKIPPED_INLINE_MAX_UNITS: usize = 256;

// RFC 0009: 0x001c record class codes (decoded:false — structure proven, semantics partial)
pub const RECORD_CLASS_INLINE_CONTEXT: u16 = 0x0000;
pub const RECORD_CLASS_PARAGRAPH_LINE: u16 = 0x0010;
pub const RECORD_CLASS_TABLE_SECTION_TRANSITION: u16 = 0x0020;
pub const RECORD_CLASS_TABLE_CELL: u16 = 0x0030;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedDocumentText {
    elements: Vec<DocumentTextElement>,
}

impl ParsedDocumentText {
    fn new(elements: Vec<DocumentTextElement>) -> Self {
        Self { elements }
    }

    pub fn from_text(text: impl Into<String>) -> Self {
        let text = text.into();
        if text.is_empty() {
            Self::default()
        } else {
            Self::new(vec![DocumentTextElement::TextRun(text)])
        }
    }

    pub fn elements(&self) -> &[DocumentTextElement] {
        &self.elements
    }

    pub fn plain_text(&self) -> String {
        let mut output = String::new();
        for element in &self.elements {
            match element {
                DocumentTextElement::TextRun(text) => output.push_str(text),
                DocumentTextElement::InlineText(segment) => output.push_str(segment.text()),
                DocumentTextElement::SkippedInlineText(_) => {}
                DocumentTextElement::ControlBoundary(_) => {}
            }
        }
        output
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentTextElement {
    TextRun(String),
    InlineText(InlineTextSegment),
    SkippedInlineText(SkippedInlineTextSegment),
    ControlBoundary(DocumentTextControl),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentTextMap {
    entries: Vec<DocumentTextMapEntry>,
    content_span: Option<DocumentTextSourceSpan>,
}

impl DocumentTextMap {
    fn new(
        entries: Vec<DocumentTextMapEntry>,
        content_span: Option<DocumentTextSourceSpan>,
    ) -> Self {
        Self {
            entries,
            content_span,
        }
    }

    pub fn entries(&self) -> &[DocumentTextMapEntry] {
        &self.entries
    }

    /// The declared content boundary, when a named TextV.01 payload is present.
    pub fn content_span(&self) -> Option<DocumentTextSourceSpan> {
        self.content_span
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentTextMapEntry {
    byte_start: usize,
    byte_end: usize,
    unit_start: usize,
    unit_end: usize,
    kind: DocumentTextMapKind,
    selector: Option<u16>,
    code: Option<u16>,
    text: String,
}

impl DocumentTextMapEntry {
    fn new(
        unit_start: usize,
        unit_end: usize,
        kind: DocumentTextMapKind,
        selector: Option<u16>,
        code: Option<u16>,
        text: String,
    ) -> Self {
        Self {
            byte_start: unit_start * 2,
            byte_end: unit_end * 2,
            unit_start,
            unit_end,
            kind,
            selector,
            code,
            text,
        }
    }

    pub fn byte_start(&self) -> usize {
        self.byte_start
    }

    pub fn byte_end(&self) -> usize {
        self.byte_end
    }

    pub fn unit_start(&self) -> usize {
        self.unit_start
    }

    pub fn unit_end(&self) -> usize {
        self.unit_end
    }

    pub fn kind(&self) -> DocumentTextMapKind {
        self.kind
    }

    pub fn selector(&self) -> Option<u16> {
        self.selector
    }

    pub fn code(&self) -> Option<u16> {
        self.code
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn contains_byte_offset(&self, offset: usize) -> bool {
        self.byte_start <= offset && offset < self.byte_end
    }

    pub fn contains_unit_offset(&self, offset: usize) -> bool {
        self.unit_start <= offset && offset < self.unit_end
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentTextMapKind {
    TextRun,
    InlineText,
    SkippedInlineText,
    ControlBoundary,
}

impl DocumentTextMapKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TextRun => "text",
            Self::InlineText => "inline",
            Self::SkippedInlineText => "skipped-inline",
            Self::ControlBoundary => "control",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineTextSegment {
    selector: u16,
    text: String,
}

impl InlineTextSegment {
    fn new(selector: u16, text: String) -> Self {
        Self { selector, text }
    }

    pub fn selector(&self) -> u16 {
        self.selector
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedInlineTextSegment {
    context: Vec<u16>,
    text: String,
    raw_bytes: Vec<u8>,
}

impl SkippedInlineTextSegment {
    fn new(context: Vec<u16>, text: String, raw_bytes: Vec<u8>) -> Self {
        Self {
            context,
            text,
            raw_bytes,
        }
    }

    pub fn selector(&self) -> Option<u16> {
        self.context.last().copied()
    }

    pub fn context(&self) -> &[u16] {
        &self.context
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn raw_bytes(&self) -> &[u8] {
        &self.raw_bytes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentTextControl {
    code: u16,
}

impl DocumentTextControl {
    fn new(code: u16) -> Self {
        Self { code }
    }

    pub fn code(&self) -> u16 {
        self.code
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentTextSourceSpan {
    byte_start: usize,
    byte_end: usize,
    unit_start: usize,
    unit_end: usize,
}

impl DocumentTextSourceSpan {
    fn new(unit_start: usize, unit_end: usize) -> Self {
        Self {
            byte_start: unit_start * 2,
            byte_end: unit_end * 2,
            unit_start,
            unit_end,
        }
    }

    pub fn byte_start(&self) -> usize {
        self.byte_start
    }

    pub fn byte_end(&self) -> usize {
        self.byte_end
    }

    pub fn unit_start(&self) -> usize {
        self.unit_start
    }

    pub fn unit_end(&self) -> usize {
        self.unit_end
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentTextPayload {
    source_name: String,
    bytes: Vec<u8>,
    parsed_text: ParsedDocumentText,
    text: String,
    decompressed_container: Option<Vec<u8>>,
}

impl DocumentTextPayload {
    fn new(
        source_name: impl Into<String>,
        bytes: Vec<u8>,
        parsed_text: ParsedDocumentText,
    ) -> Self {
        let text = parsed_text.plain_text();
        Self {
            source_name: source_name.into(),
            bytes,
            parsed_text,
            text,
            decompressed_container: None,
        }
    }

    pub fn source_name(&self) -> &str {
        &self.source_name
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Validated inner CFB already reached by the shared decompression budget.
    /// Model loaders can reuse it for auxiliary streams without another decode.
    pub fn decompressed_container(&self) -> Option<&[u8]> {
        self.decompressed_container.as_deref()
    }

    /// Transfers the already decoded inner CFB without copying or decompressing it again.
    pub fn into_decompressed_container(self) -> Option<Vec<u8>> {
        self.decompressed_container
    }

    pub fn parsed_text(&self) -> &ParsedDocumentText {
        &self.parsed_text
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

pub fn read_document_text_payload(data: &[u8]) -> Result<DocumentTextPayload> {
    read_document_text_payload_with_limits(data, ParseLimits::DEFAULT)
}

/// Reads document text from already allocated input with explicit resource limits.
///
/// Each LH5 member and the combined output of every member reached by this call are limited. The
/// input check occurs after the caller has allocated `data`.
pub fn read_document_text_payload_with_limits(
    data: &[u8],
    limits: ParseLimits,
) -> Result<DocumentTextPayload> {
    let mut budget = limits.decompression_budget();
    read_document_text_payload_with_budget(data, &mut budget)
}

/// Reads document text while sharing a cumulative LH5 output budget with other readers.
///
/// This is public only for composition between rjtd crates; downstream callers should prefer
/// [`read_document_text_payload_with_limits`]. It is not a stable downstream API.
pub fn read_document_text_payload_with_budget(
    data: &[u8],
    budget: &mut DecompressionBudget,
) -> Result<DocumentTextPayload> {
    budget.check_input_size(data.len())?;
    match read_cfb_stream(data, DOCUMENT_TEXT_PATH) {
        Ok(stream) => Ok(DocumentTextPayload::new(
            DOCUMENT_TEXT_PATH,
            stream.clone(),
            parse_document_text(&stream),
        )),
        Err(Error::NotFound(_)) => read_compressed_or_embedded_document_text(data, budget),
        Err(error) => Err(error),
    }
}

pub fn read_document_text_stream(data: &[u8]) -> Result<Vec<u8>> {
    Ok(read_document_text_payload(data)?.bytes)
}

fn read_compressed_or_embedded_document_text(
    data: &[u8],
    budget: &mut DecompressionBudget,
) -> Result<DocumentTextPayload> {
    let stream = match read_cfb_stream(data, COMPRESSED_DOCUMENT_PATH) {
        Ok(stream) => stream,
        Err(Error::NotFound(_)) => return read_embedded_document_text(data),
        Err(error) => return Err(error),
    };

    if !is_just_compressed_document(&stream) {
        return read_embedded_document_text(data);
    }

    let inner_document = decompress_just_compressed_document_with_budget(&stream, budget)?;
    let bytes = read_cfb_stream(&inner_document, DOCUMENT_TEXT_PATH)?;
    let parsed_text = parse_document_text(&bytes);
    let mut payload = DocumentTextPayload::new(DOCUMENT_TEXT_PATH, bytes, parsed_text);
    payload.decompressed_container = Some(inner_document);
    Ok(payload)
}

pub fn has_embedded_document_text(data: &[u8]) -> bool {
    embedded_document_text(data).is_some()
}

fn read_embedded_document_text(data: &[u8]) -> Result<DocumentTextPayload> {
    embedded_document_text(data)
        .ok_or_else(|| Error::NotFound(format!("stream `{DOCUMENT_TEXT_PATH}`")))
}

fn embedded_document_text(data: &[u8]) -> Option<DocumentTextPayload> {
    let offsets = find_document_text_magic_offsets(data);
    let mut bytes = Vec::new();
    let mut text_parts = Vec::new();

    for (index, start) in offsets.iter().copied().enumerate() {
        let next_start = offsets.get(index + 1).copied().unwrap_or(data.len());
        let end = next_start.min(start.saturating_add(EMBEDDED_DOCUMENT_TEXT_MAX_SPAN));
        if end <= start {
            continue;
        }
        let fragment = &data[start..end];
        // A physical-file fragment may cross sector or object boundaries. Its
        // declared logical length cannot safely truncate salvageable text.
        let range = text_segment_range(fragment).map(|range| range.start..fragment.len() / 2);
        let text = clean_embedded_text(&parse_document_text_range(fragment, range).plain_text());
        if text.trim().is_empty() || text_parts.iter().any(|part| part == &text) {
            continue;
        }

        if !bytes.is_empty() {
            bytes.extend_from_slice(&[0, 0]);
        }
        bytes.extend_from_slice(fragment);
        text_parts.push(text);
    }

    if text_parts.is_empty() {
        None
    } else {
        Some(DocumentTextPayload::new(
            EMBEDDED_DOCUMENT_TEXT_PATH,
            bytes,
            ParsedDocumentText::from_text(text_parts.join("\n")),
        ))
    }
}

fn clean_embedded_text(text: &str) -> String {
    text.split(['\r', '\n'])
        .filter_map(|line| {
            let line = line.trim_matches('\0');
            if line.trim().is_empty() || !is_plausible_embedded_line(line) {
                None
            } else {
                Some(line)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_plausible_embedded_line(line: &str) -> bool {
    let mut total = 0usize;
    let mut plausible = 0usize;

    for character in line.chars().filter(|character| !character.is_whitespace()) {
        total += 1;
        if is_plausible_embedded_character(character) {
            plausible += 1;
        }
    }

    total > 0 && plausible * 100 >= total * 80
}

fn is_plausible_embedded_character(character: char) -> bool {
    character.is_ascii_graphic()
        || matches!(
            character as u32,
            0x3000..=0x30ff
                | 0x31f0..=0x31ff
                | 0x3200..=0x33ff
                | 0x4e00..=0x9fff
                | 0xff00..=0xffef
        )
        || matches!(
            character,
            '、' | '。'
                | '・'
                | '「'
                | '」'
                | '『'
                | '』'
                | '【'
                | '】'
                | '（'
                | '）'
                | '［'
                | '］'
                | '→'
                | '←'
                | '↑'
                | '↓'
                | '～'
                | '…'
                | '◎'
                | '○'
                | '●'
                | '◆'
                | '☆'
                | '★'
                | '※'
        )
}

fn find_document_text_magic_offsets(data: &[u8]) -> Vec<usize> {
    data.windows(DOCUMENT_TEXT_MAGIC.len())
        .enumerate()
        .filter_map(|(offset, window)| (window == DOCUMENT_TEXT_MAGIC).then_some(offset))
        .collect()
}

pub fn extract_document_text(data: &[u8]) -> String {
    parse_document_text(data).plain_text()
}

const TEXT_SEGMENT_NAME: &[u8; 8] = b"TextV.01";

// Named TextV.01 content starts at unit 16 and may begin with visible text before
// any record marker. Its u32 length excludes the following style section.
// Older/fragment streams without this header retain marker-based recovery.
fn text_segment_range(data: &[u8]) -> Option<std::ops::Range<usize>> {
    if !data.starts_with(DOCUMENT_TEXT_MAGIC) || data.get(20..28)? != TEXT_SEGMENT_NAME {
        return None;
    }
    let length = u32::from_be_bytes(data.get(28..32)?.try_into().ok()?) as usize;
    Some(16..16usize.saturating_add(length).min(data.len() / 2))
}

pub fn parse_document_text(data: &[u8]) -> ParsedDocumentText {
    parse_document_text_range(data, text_segment_range(data))
}

fn parse_document_text_range(
    data: &[u8],
    range: Option<std::ops::Range<usize>>,
) -> ParsedDocumentText {
    let units = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
        .collect::<Vec<_>>();
    let mut elements = Vec::new();
    let mut run = String::new();
    let mut reading_text = range.is_some();
    let mut index = range.as_ref().map_or(0, |range| range.start);
    let units = &units[..range.as_ref().map_or(units.len(), |range| range.end)];

    while index < units.len() {
        let code = units[index];
        // A row header record holds no text. Read word by word, a 0x001d among
        // its words would skip the text up to the next 0x001e, and the word
        // after a 0x001f would become text. The record ends in 0x001f, so text
        // follows it.
        if let Some(end) = row_header_record_end(units, index) {
            if reading_text {
                push_run(&mut elements, &mut run);
                elements.push(DocumentTextElement::ControlBoundary(
                    DocumentTextControl::new(code),
                ));
            }
            reading_text = true;
            index = end;
            continue;
        }

        if code == TEXT_RUN_MARKER {
            push_run(&mut elements, &mut run);
            reading_text = true;
            index += 1;
            continue;
        }

        if code == INLINE_TEXT_START {
            push_run(&mut elements, &mut run);
            reading_text = false;
            if let Some(selector) = inline_text_selector(units, index) {
                index = push_inline_segment(&mut elements, units, index, selector);
            } else if let Some((segment, next_index)) = read_skipped_inline_segment(units, index) {
                elements.push(DocumentTextElement::SkippedInlineText(segment));
                index = next_index;
            } else {
                elements.push(DocumentTextElement::ControlBoundary(
                    DocumentTextControl::new(code),
                ));
                index += 1;
            }
            continue;
        }

        if reading_text {
            if let Some(character) = text_scalar_at(units, index) {
                run.push(character);
                index += character.len_utf16() - 1;
            } else {
                push_run(&mut elements, &mut run);
                elements.push(DocumentTextElement::ControlBoundary(
                    DocumentTextControl::new(code),
                ));
                reading_text = code == TEXT_ROW_DELIMITER || (code == 0x000c && range.is_some());
            }
        }

        index += 1;
    }

    push_run(&mut elements, &mut run);
    ParsedDocumentText::new(elements)
}

pub fn map_document_text(data: &[u8]) -> DocumentTextMap {
    map_document_text_range(data, text_segment_range(data))
}

/// Maps an already delimited TextV.01 content payload, with source offsets
/// relative to that payload. Leading text does not require a record marker.
pub fn map_document_text_content(data: &[u8]) -> DocumentTextMap {
    map_document_text_range(data, Some(0..data.len() / 2))
}

fn map_document_text_range(data: &[u8], range: Option<std::ops::Range<usize>>) -> DocumentTextMap {
    let content_span = range
        .as_ref()
        .map(|range| DocumentTextSourceSpan::new(range.start, range.end));
    let units = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_be_bytes([chunk[0], chunk[1]]))
        .collect::<Vec<_>>();
    let mut entries = Vec::new();
    let mut run = String::new();
    let mut run_start = 0usize;
    let mut reading_text = range.is_some();
    let mut index = range.as_ref().map_or(0, |range| range.start);
    let units = &units[..range.as_ref().map_or(units.len(), |range| range.end)];

    while index < units.len() {
        let code = units[index];
        // As in parse_document_text_range.
        if let Some(end) = row_header_record_end(units, index) {
            if reading_text {
                push_map_run(&mut entries, &mut run, run_start, index);
                push_map_control(&mut entries, index, code);
            }
            reading_text = true;
            index = end;
            continue;
        }

        if code == TEXT_RUN_MARKER {
            push_map_run(&mut entries, &mut run, run_start, index);
            reading_text = true;
            index += 1;
            continue;
        }

        if code == INLINE_TEXT_START {
            push_map_run(&mut entries, &mut run, run_start, index);
            reading_text = false;
            if let Some(selector) = inline_text_selector(units, index) {
                index = push_mapped_inline_segment(&mut entries, units, index, selector);
            } else if let Some((segment, next_index)) = read_skipped_inline_segment(units, index) {
                entries.push(DocumentTextMapEntry::new(
                    index,
                    next_index,
                    DocumentTextMapKind::SkippedInlineText,
                    segment.selector(),
                    None,
                    segment.text().to_string(),
                ));
                index = next_index;
            } else {
                push_map_control(&mut entries, index, code);
                index += 1;
            }
            continue;
        }

        if reading_text {
            if let Some(character) = text_scalar_at(units, index) {
                if run.is_empty() {
                    run_start = index;
                }
                run.push(character);
                index += character.len_utf16() - 1;
            } else {
                push_map_run(&mut entries, &mut run, run_start, index);
                push_map_control(&mut entries, index, code);
                reading_text = code == TEXT_ROW_DELIMITER || (code == 0x000c && range.is_some());
            }
        }

        index += 1;
    }

    push_map_run(&mut entries, &mut run, run_start, units.len());
    DocumentTextMap::new(entries, content_span)
}

fn push_run(elements: &mut Vec<DocumentTextElement>, run: &mut String) {
    if !run.is_empty() {
        elements.push(DocumentTextElement::TextRun(std::mem::take(run)));
        run.clear();
    }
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

fn push_inline_segment(
    elements: &mut Vec<DocumentTextElement>,
    units: &[u16],
    start: usize,
    selector: u16,
) -> usize {
    let mut index = start + 1;
    let mut text = String::new();
    while index < units.len() {
        let code = units[index];
        if code == INLINE_TEXT_END {
            if !text.is_empty() {
                elements.push(DocumentTextElement::InlineText(InlineTextSegment::new(
                    selector, text,
                )));
            }
            return index + 1;
        }

        if let Some(character) = text_scalar_at(units, index) {
            text.push(character);
            index += character.len_utf16() - 1;
        }
        index += 1;
    }

    if !text.is_empty() {
        elements.push(DocumentTextElement::InlineText(InlineTextSegment::new(
            selector, text,
        )));
    }
    index
}

fn push_mapped_inline_segment(
    entries: &mut Vec<DocumentTextMapEntry>,
    units: &[u16],
    start: usize,
    selector: u16,
) -> usize {
    let mut index = start + 1;
    let mut text = String::new();
    while index < units.len() {
        let code = units[index];
        if code == INLINE_TEXT_END {
            entries.push(DocumentTextMapEntry::new(
                start,
                index + 1,
                DocumentTextMapKind::InlineText,
                Some(selector),
                None,
                text,
            ));
            return index + 1;
        }

        if let Some(character) = text_scalar_at(units, index) {
            text.push(character);
            index += character.len_utf16() - 1;
        }
        index += 1;
    }

    entries.push(DocumentTextMapEntry::new(
        start,
        index,
        DocumentTextMapKind::InlineText,
        Some(selector),
        None,
        text,
    ));
    index
}

fn push_map_run(
    entries: &mut Vec<DocumentTextMapEntry>,
    run: &mut String,
    run_start: usize,
    run_end: usize,
) {
    if !run.is_empty() {
        entries.push(DocumentTextMapEntry::new(
            run_start,
            run_end,
            DocumentTextMapKind::TextRun,
            None,
            None,
            std::mem::take(run),
        ));
        run.clear();
    }
}

fn push_map_control(entries: &mut Vec<DocumentTextMapEntry>, index: usize, code: u16) {
    entries.push(DocumentTextMapEntry::new(
        index,
        index + 1,
        DocumentTextMapKind::ControlBoundary,
        None,
        Some(code),
        String::new(),
    ));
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

fn units_to_be_bytes(units: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(units.len() * 2);
    for unit in units {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::{
        DocumentTextElement, DocumentTextMapKind, DocumentTextRowHeaderPair,
        DocumentTextRowHeaderPairClassification, EMBEDDED_DOCUMENT_TEXT_PATH,
        SKIPPED_INLINE_MAX_UNITS, extract_document_text, map_document_text, parse_document_text,
        parse_document_text_row_headers, read_document_text_payload, read_document_text_stream,
        units_to_be_bytes,
    };
    use crate::compressed_document::is_just_compressed_document;
    use std::io::{Cursor, Write};
    use std::path::PathBuf;

    #[test]
    fn extracts_utf16be_runs_after_text_marker() {
        let mut bytes = b"SsmgV.01".to_vec();
        bytes.extend_from_slice(&[0x00, 0x1f]);
        for unit in "銀河".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        bytes.extend_from_slice(&[0x00, 0x1c]);
        bytes.extend_from_slice(&[0x00, 0x1f]);
        for unit in "鉄道\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }

        assert_eq!(extract_document_text(&bytes), "銀河鉄道\n");
    }

    #[test]
    fn ignores_bytes_before_text_marker() {
        let mut bytes = vec![0x53, 0x73, 0x6d, 0x67, 0x00, 0x10, 0x00, 0x20];
        bytes.extend_from_slice(&[0x00, 0x1f]);
        for unit in "本文".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }

        assert_eq!(extract_document_text(&bytes), "本文");
    }

    #[test]
    fn treats_c1_control_codes_as_boundaries() {
        let mut bytes = vec![0x00, 0x1f];
        for unit in "目次".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        bytes.extend_from_slice(&[0x00, 0x90]);
        for unit in "ignored".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }

        assert_eq!(extract_document_text(&bytes), "目次");
    }

    #[test]
    fn continues_text_after_row_delimiter_inside_text_run() {
        let mut bytes = vec![0x00, 0x1f, 0x00, 0x0e];
        for unit in "１，次の計算をしなさい\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        extend_units(&mut bytes, &[0x001c]);

        assert_eq!(extract_document_text(&bytes), "１，次の計算をしなさい\n");

        let map = map_document_text(&bytes);
        assert_eq!(
            map.entries()[0].kind(),
            DocumentTextMapKind::ControlBoundary
        );
        assert_eq!(map.entries()[0].code(), Some(0x000e));
        assert_eq!(map.entries()[1].kind(), DocumentTextMapKind::TextRun);
        assert_eq!(map.entries()[1].unit_start(), 2);
        assert_eq!(map.entries()[1].text(), "１，次の計算をしなさい\n");
    }

    #[test]
    fn extracts_display_inline_segments_without_phonetic_annotations() {
        let mut bytes = vec![0x00, 0x1f];
        for unit in "一、".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        extend_units(
            &mut bytes,
            &[0x001c, 0x0001, 0x0007, 0x0000, 0x0000, 0x0003, 0x001d],
        );
        for unit in "午后".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        extend_units(&mut bytes, &[0x001e, 0x0005, 0x0000, 0x0001, 0x001f]);
        extend_units(
            &mut bytes,
            &[0x001c, 0x0001, 0x0007, 0x0000, 0x0001, 0x0082, 0x001d],
        );
        for unit in "ごご".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        extend_units(&mut bytes, &[0x001e, 0x0005, 0x0000, 0x0001, 0x001f]);
        for unit in "の授業".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }

        assert_eq!(extract_document_text(&bytes), "一、午后の授業");

        let parsed = parse_document_text(&bytes);
        let skipped = parsed
            .elements()
            .iter()
            .find_map(|element| match element {
                DocumentTextElement::SkippedInlineText(segment) => Some(segment),
                _ => None,
            })
            .expect("phonetic annotation should be preserved as skipped inline text");
        assert_eq!(skipped.selector(), Some(0x0082));
        assert_eq!(skipped.text(), "ごご");
        assert!(!skipped.raw_bytes().is_empty());
    }

    /// The units after a ruby base: the separator, the annotation segment and
    /// the separator again.
    fn ruby_tail(annotation: u16) -> Vec<u16> {
        let mut tail = vec![0x0005, 0x0000, 0x0001, 0x001f];
        tail.extend([0x001c, 0x0001, 0x0007, 0x0000, 0x0001, annotation, 0x001d]);
        tail.extend("ごご".encode_utf16());
        tail.extend([0x001e, 0x0005, 0x0000, 0x0001, 0x001f]);
        tail
    }

    fn text_with_ruby_base(selector: u16, base: &str, tail: &[u16]) -> Vec<u8> {
        let mut units = vec![0x001f];
        units.extend("一、".encode_utf16());
        units.extend([0x001c, 0x0001, 0x0007, 0x0000, 0x0000, selector, 0x001d]);
        units.extend(base.encode_utf16());
        units.push(0x001e);
        units.extend(tail);
        units.extend("の授業".encode_utf16());
        let mut bytes = Vec::new();
        extend_units(&mut bytes, &units);
        bytes
    }

    #[test]
    fn reads_centered_and_right_aligned_ruby_bases() {
        for (selector, annotation) in [
            (0x0009, 0x0088),
            (0x0009, 0x0888),
            (0x0011, 0x0090),
            (0x0011, 0x0890),
        ] {
            let bytes = text_with_ruby_base(selector, "午后", &ruby_tail(annotation));
            assert_eq!(
                extract_document_text(&bytes),
                "一、午后の授業",
                "{selector:#06x}/{annotation:#06x}"
            );
        }
    }

    #[test]
    fn maps_a_right_aligned_ruby_base_as_inline_text() {
        let bytes = text_with_ruby_base(0x0011, "午后", &ruby_tail(0x0890));
        let map = map_document_text(&bytes);
        let base = map
            .entries()
            .iter()
            .find(|entry| entry.text() == "午后")
            .expect("the base should be mapped");
        assert_eq!(base.kind(), DocumentTextMapKind::InlineText);
        assert_eq!(base.selector(), Some(0x0011));
    }

    #[test]
    fn keeps_segments_without_their_ruby_annotation_skipped() {
        let changed = |at: usize, value: u16| {
            let mut tail = ruby_tail(0x0088);
            tail[at] = value;
            tail
        };
        let separator_only = ruby_tail(0x0088)[..4].to_vec();
        for (selector, tail) in [
            (0x0005, ruby_tail(0x0088)),
            (0x0009, separator_only.clone()),
            (0x0011, separator_only),
            (0x0009, ruby_tail(0x0090)),
            (0x0011, ruby_tail(0x0088)),
            (0x0009, changed(2, 0x0000)),
            (0x0009, changed(8, 0x0002)),
            (0x0009, changed(10, 0x3042)),
        ] {
            let bytes = text_with_ruby_base(selector, "午后", &tail);
            let parsed = parse_document_text(&bytes);
            assert!(
                parsed.elements().iter().any(|element| matches!(
                    element,
                    DocumentTextElement::SkippedInlineText(segment)
                        if segment.selector() == Some(selector) && segment.text() == "午后"
                )),
                "{selector:#06x}/{tail:04x?}"
            );
            assert!(!parsed.plain_text().contains("午后"));
        }
    }

    #[test]
    fn keeps_a_ruby_base_at_the_end_of_the_data_skipped() {
        let bytes = text_with_ruby_base(0x0009, "午后", &ruby_tail(0x0088));
        let opener_end = 2 * (1 + 2 + 7 + 2 + 1 + 11);
        for length in (0..opener_end).step_by(2) {
            assert!(!extract_document_text(&bytes[..length]).contains("午后"));
        }
        assert_eq!(extract_document_text(&bytes[..opener_end]), "一、午后");
    }

    #[test]
    fn looks_for_a_ruby_annotation_up_to_the_inline_limit() {
        let text = |length: usize| {
            let base = "あ".repeat(length);
            parse_document_text(&text_with_ruby_base(0x0009, &base, &ruby_tail(0x0088)))
        };
        let longest = "あ".repeat(SKIPPED_INLINE_MAX_UNITS - 1);
        assert_eq!(
            text(SKIPPED_INLINE_MAX_UNITS - 1).plain_text(),
            format!("一、{longest}の授業")
        );
        assert!(
            text(SKIPPED_INLINE_MAX_UNITS)
                .elements()
                .iter()
                .all(|element| !matches!(element, DocumentTextElement::InlineText(_)))
        );
    }

    #[test]
    fn parses_document_text_into_structured_elements() {
        let mut bytes = vec![0x00, 0x1f];
        for unit in "一、".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        extend_units(
            &mut bytes,
            &[0x001c, 0x0001, 0x0007, 0x0000, 0x0000, 0x0003, 0x001d],
        );
        for unit in "午后".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        extend_units(&mut bytes, &[0x001e, 0x0005, 0x0000, 0x0001, 0x001f]);
        for unit in "の授業".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }

        let parsed = parse_document_text(&bytes);

        assert_eq!(parsed.plain_text(), "一、午后の授業");
        assert_eq!(parsed.elements().len(), 4);
        assert_eq!(
            parsed.elements()[0],
            DocumentTextElement::TextRun("一、".into())
        );
        match &parsed.elements()[1] {
            DocumentTextElement::ControlBoundary(control) => {
                assert_eq!(control.code(), 0x001c);
            }
            other => panic!("expected control boundary, got {other:?}"),
        }
        match &parsed.elements()[2] {
            DocumentTextElement::InlineText(segment) => {
                assert_eq!(segment.selector(), 0x0003);
                assert_eq!(segment.text(), "午后");
            }
            other => panic!("expected inline text segment, got {other:?}"),
        }
        assert_eq!(
            parsed.elements()[3],
            DocumentTextElement::TextRun("の授業".into())
        );
    }

    #[test]
    fn maps_document_text_elements_to_byte_and_unit_ranges() {
        let mut bytes = b"SsmgV.01".to_vec();
        bytes.extend_from_slice(&[0x00, 0x1f]);
        for unit in "銀河".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        bytes.extend_from_slice(&[0x00, 0x1c]);
        bytes.extend_from_slice(&[0x00, 0x1f]);
        for unit in "鉄道\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }

        let map = map_document_text(&bytes);

        assert_eq!(map.entries().len(), 3);
        assert_eq!(map.entries()[0].kind(), DocumentTextMapKind::TextRun);
        assert_eq!(map.entries()[0].byte_start(), 10);
        assert_eq!(map.entries()[0].byte_end(), 14);
        assert_eq!(map.entries()[0].unit_start(), 5);
        assert_eq!(map.entries()[0].unit_end(), 7);
        assert_eq!(map.entries()[0].text(), "銀河");
        assert!(map.entries()[0].contains_byte_offset(10));
        assert!(map.entries()[0].contains_unit_offset(5));
        assert_eq!(
            map.entries()[1].kind(),
            DocumentTextMapKind::ControlBoundary
        );
        assert_eq!(map.entries()[1].code(), Some(0x001c));
        assert_eq!(map.entries()[2].text(), "鉄道\n");
    }

    #[test]
    fn extracts_template_placeholder_inline_segments() {
        let mut bytes = Vec::new();
        extend_units(
            &mut bytes,
            &[0x001c, 0x0001, 0x0007, 0x0000, 0x0000, 0x0001, 0x001d],
        );
        for unit in "○○○".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        extend_units(&mut bytes, &[0x001e, 0x001f]);
        for unit in "賞".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }

        assert_eq!(extract_document_text(&bytes), "○○○賞");
    }

    #[test]
    fn skips_template_instruction_inline_segments() {
        let mut bytes = Vec::new();
        extend_units(
            &mut bytes,
            &[0x001c, 0x0001, 0x0007, 0x0000, 0x0001, 0x0000, 0x001d],
        );
        for unit in "名前を入力してください。".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        extend_units(&mut bytes, &[0x001e, 0x001f]);
        for unit in "本文".encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }

        assert_eq!(extract_document_text(&bytes), "本文");

        let parsed = parse_document_text(&bytes);
        let skipped = parsed
            .elements()
            .iter()
            .find_map(|element| match element {
                DocumentTextElement::SkippedInlineText(segment) => Some(segment),
                _ => None,
            })
            .expect("template instruction should be preserved as skipped inline text");
        assert_eq!(skipped.selector(), Some(0x0000));
        assert_eq!(skipped.text(), "名前を入力してください。");
    }

    #[test]
    fn does_not_consume_unbounded_skipped_inline_segments() {
        let mut bytes = Vec::new();
        extend_units(
            &mut bytes,
            &[0x001c, 0x0001, 0x0007, 0x0000, 0x0001, 0x0082, 0x001d],
        );
        for _ in 0..(SKIPPED_INLINE_MAX_UNITS + 2) {
            bytes.extend_from_slice(&0x3042_u16.to_be_bytes());
        }
        bytes.extend_from_slice(&[0x00, 0x1e]);

        let parsed = parse_document_text(&bytes);

        assert!(
            parsed
                .elements()
                .iter()
                .all(|element| { !matches!(element, DocumentTextElement::SkippedInlineText(_)) })
        );
        assert!(parsed.elements().iter().any(|element| matches!(
            element,
            DocumentTextElement::ControlBoundary(control) if control.code() == 0x001d
        )));
    }

    #[test]
    fn detects_just_compressed_document_payload() {
        assert!(is_just_compressed_document(
            b"\x26\0JustCompressedDocument\0payload"
        ));
        assert!(!is_just_compressed_document(b"DocumentText"));
    }

    #[test]
    fn reports_compressed_document_when_document_text_is_absent() {
        let bytes = cfb_with_stream(
            "/JSCompDocument",
            b"\x26\0JustCompressedDocument\0-lh5-\0payload",
        );
        let error = read_document_text_stream(&bytes).unwrap_err();

        assert!(error.to_string().contains("invalid data"));
    }

    #[test]
    fn reports_missing_document_text_without_known_compressed_payload() {
        let bytes = cfb_with_stream("/Other", b"payload");
        let error = read_document_text_stream(&bytes).unwrap_err();

        assert!(error.to_string().contains("not found"));
    }

    #[test]
    fn reads_embedded_document_text_when_named_stream_is_absent() {
        let mut embedded = b"prefix SsmgV.01".to_vec();
        embedded.extend_from_slice(&[0x00, 0x1f]);
        for unit in "Note".encode_utf16() {
            embedded.extend_from_slice(&unit.to_be_bytes());
        }
        let bytes = cfb_with_stream("/JSSlipObject1", &embedded);

        let payload = read_document_text_payload(&bytes).unwrap();

        assert_eq!(payload.source_name(), EMBEDDED_DOCUMENT_TEXT_PATH);
        assert_eq!(payload.text(), "Note");
        assert!(payload.bytes().starts_with(b"SsmgV.01"));
    }

    #[test]
    fn embedded_document_text_drops_implausible_noise_lines() {
        let mut embedded = b"SsmgV.01".to_vec();
        embedded.extend_from_slice(&[0x00, 0x1f]);
        for unit in "NoteĀ́āāāā蔭\u{f706}\r本文".encode_utf16() {
            embedded.extend_from_slice(&unit.to_be_bytes());
        }
        let bytes = cfb_with_stream("/JSSlipObject1", &embedded);

        let payload = read_document_text_payload(&bytes).unwrap();

        assert_eq!(payload.text(), "本文");
    }

    /// A `0x001c 0x0010` record: the two words, the length, a zero, the items
    /// as `tag, count, values`, `0xffff`, a zero and the four footer words.
    fn row_header_words(items: &[(u16, Vec<u16>)]) -> Vec<u16> {
        let body = items
            .iter()
            .flat_map(|(tag, values)| [&[*tag, values.len() as u16], values.as_slice()].concat())
            .collect::<Vec<_>>();
        let len = body.len() as u16 + 10;
        let mut words = vec![0x001c, 0x0010, len, 0x0000];
        words.extend(body);
        words.extend([0xffff, 0x0000, len, 0x0000, 0x0010, 0x001f]);
        words
    }

    /// `count` even values that are not control words, with `changes` applied.
    fn values(count: usize, changes: &[(usize, u16)]) -> Vec<u16> {
        let mut values = vec![0x0030; count];
        for &(index, value) in changes {
            values[index] = value;
        }
        values
    }

    /// Text, the record, text, an inline region with selector 3, text.
    fn text_around(record: &[u16]) -> Vec<u8> {
        let mut bytes = vec![0x00, 0x1f];
        extend_units(&mut bytes, &"前の行".encode_utf16().collect::<Vec<_>>());
        extend_units(&mut bytes, record);
        extend_units(&mut bytes, &"行".encode_utf16().collect::<Vec<_>>());
        extend_units(
            &mut bytes,
            &[0x001c, 0x0001, 0x0007, 0x0000, 0x0000, 0x0003, 0x001d],
        );
        extend_units(&mut bytes, &"項目".encode_utf16().collect::<Vec<_>>());
        extend_units(&mut bytes, &[0x001e, 0x0005, 0x0000, 0x0001, 0x001f]);
        extend_units(&mut bytes, &"後".encode_utf16().collect::<Vec<_>>());
        bytes
    }

    const LINE_PITCH_ITEM: (u16, [u16; 4]) = (0x0020, [0x0002, 0x0000, 0x0002, 0x0000]);

    /// Row header records with a `0x001d` or a `0x001f` among their words.
    fn row_header_records() -> Vec<(&'static str, Vec<u16>)> {
        let table_row = |values: Vec<u16>| row_header_words(&[(0x008f, values)]);
        vec![
            (
                "no table row, 0x001d as a value",
                row_header_words(&[(0x0022, vec![0x8000, 0x001d]), (0x0023, vec![0x8000, 0])]),
            ),
            (
                "no table row, 0x001f before a printable tag",
                row_header_words(&[(0x0022, vec![0x8000, 0x001f]), (0x0023, vec![0x8000, 0])]),
            ),
            (
                "no table row, 0x001d as the length",
                row_header_words(&[
                    (0x0017, vec![1]),
                    (0x0020, vec![2, 0, 2, 0]),
                    (0x0024, vec![2]),
                    (0x0026, vec![0, 2, 0, 2, 0]),
                ]),
            ),
            ("a count past the end of the list", {
                let mut record = table_row(values(17, &[]));
                record[5] = 0x0012;
                record
            }),
            ("a count short of the end of the list", {
                let mut record = table_row(values(17, &[]));
                record[5] = 0x0010;
                record
            }),
            ("no 0xffff after the list", {
                let mut record = table_row(values(17, &[]));
                record[23] = 0x0000;
                record
            }),
            // 17 values make a record of length 29, 29 and 31 values a count.
            ("0x001d as the length", table_row(values(17, &[]))),
            ("0x001d as the count", table_row(values(29, &[]))),
            ("0x001f as the count", table_row(values(31, &[]))),
            ("0x001d as a value", table_row(values(11, &[(5, 0x001d)]))),
            ("0x001f as a value", table_row(values(11, &[(5, 0x001f)]))),
            (
                "0x001f before a no-break space",
                table_row(values(31, &[(0, 0x00a0)])),
            ),
            (
                "0x001f in the last value",
                table_row(values(11, &[(10, 0x001f)])),
            ),
            (
                "an item before the table row",
                row_header_words(&[
                    (LINE_PITCH_ITEM.0, LINE_PITCH_ITEM.1.to_vec()),
                    (0x008f, values(11, &[(3, 0x001d), (7, 0x001f)])),
                ]),
            ),
            (
                "an item after the table row, and one without values",
                row_header_words(&[
                    (0x0030, vec![]),
                    (0x008f, values(7, &[])),
                    (0x0030, values(4, &[(1, 0x001d), (3, 0x001f)])),
                ]),
            ),
        ]
    }

    #[test]
    fn reads_no_text_from_row_header_records_and_keeps_the_text_after_them() {
        for (name, record) in row_header_records() {
            let bytes = text_around(&record);
            assert_eq!(extract_document_text(&bytes), "前の行行項目後", "{name}");

            let elements = parse_document_text(&bytes).elements().to_vec();
            assert!(
                !elements
                    .iter()
                    .any(|element| matches!(element, DocumentTextElement::SkippedInlineText(_))),
                "{name}"
            );
            // The record start is kept as one control boundary.
            assert!(matches!(
                &elements[1],
                DocumentTextElement::ControlBoundary(control) if control.code() == 0x001c
            ));
            assert!(
                matches!(&elements[2], DocumentTextElement::TextRun(text) if text == "行"),
                "{name}"
            );
        }
    }

    #[test]
    fn maps_the_text_after_row_header_records() {
        for (name, record) in row_header_records() {
            let bytes = text_around(&record);
            let expected_start = 4 + record.len();
            // The same words as the content of a sheet, without a leading mark.
            let content = &bytes[2..];
            for (map, shift) in [
                (map_document_text(&bytes), 0),
                (super::map_document_text_content(content), 1),
            ] {
                let texts = map
                    .entries()
                    .iter()
                    .filter(|entry| !entry.text().is_empty())
                    .map(|entry| (entry.kind(), entry.text(), entry.unit_start()))
                    .collect::<Vec<_>>();
                let region = expected_start + 1 + 6;
                assert_eq!(
                    texts,
                    [
                        (DocumentTextMapKind::TextRun, "前の行", 1 - shift),
                        (DocumentTextMapKind::TextRun, "行", expected_start - shift),
                        (DocumentTextMapKind::InlineText, "項目", region - shift),
                        (DocumentTextMapKind::TextRun, "後", region + 8 - shift),
                    ],
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn still_reads_words_without_the_frame_one_by_one() {
        let table_row = row_header_words(&[(0x008f, values(17, &[]))]);
        let changed = |index: usize, word: u16| {
            let mut record = table_row.clone();
            record[index] = word;
            record
        };
        for (name, record) in [
            ("another length in the footer", changed(25, 0x001b)),
            ("no zero in the footer", changed(26, 0x0001)),
            ("another class in the footer", changed(27, 0x0011)),
            ("no 0x001f at the end", changed(28, 0x0030)),
            ("another record class", changed(1, 0x0030)),
        ] {
            let bytes = text_around(&record);
            assert!(!extract_document_text(&bytes).contains("項目"), "{name}");
            assert!(
                map_document_text(&bytes)
                    .entries()
                    .iter()
                    .any(|entry| entry.kind() == DocumentTextMapKind::SkippedInlineText),
                "{name}"
            );
        }
    }

    #[test]
    fn starts_text_after_a_row_header_record_that_no_text_precedes() {
        for (name, record) in row_header_records() {
            let mut bytes = Vec::new();
            extend_units(&mut bytes, &record);
            extend_units(&mut bytes, &"行".encode_utf16().collect::<Vec<_>>());

            let elements = parse_document_text(&bytes).elements().to_vec();
            assert!(
                matches!(&elements[..], [DocumentTextElement::TextRun(text)] if text == "行"),
                "{name}: {elements:?}"
            );
            let map = map_document_text(&bytes);
            assert_eq!(map.entries().len(), 1, "{name}");
            assert_eq!(map.entries()[0].unit_start(), record.len(), "{name}");
        }
    }

    #[test]
    fn reads_a_row_header_record_word_by_word_when_the_text_segment_ends_inside_it() {
        let mut units = "本文".encode_utf16().collect::<Vec<_>>();
        units.extend(row_header_words(&[(0x008f, values(11, &[(5, 0x001f)]))]));
        let whole = text_segment_fixture(&units, 1);
        assert_eq!(extract_document_text(&whole), "本文");

        // Without its last word the record has no frame, and the values after
        // its 0x001f are read as before.
        let cut = text_segment_fixture(&units[..units.len() - 1], 1);
        assert_eq!(extract_document_text(&cut), "本文00000");
    }

    #[test]
    fn row_header_inventory_keeps_its_frame_check() {
        let record = row_header_words(&[(0x008f, values(17, &[]))]);
        let inventory = |units: &[u16]| {
            let mut bytes = Vec::new();
            extend_units(&mut bytes, units);
            parse_document_text_row_headers(&bytes).len()
        };
        assert_eq!(inventory(&record), 1);
        // The inventory does not read the list of items.
        let mut other_list = record.clone();
        other_list[5] = 0x0012;
        assert_eq!(inventory(&other_list), 1);
        assert_eq!(inventory(&record[..28]), 0);
        for index in [0, 1, 2, 25, 26, 27, 28] {
            let mut changed = record.clone();
            changed[index] += 1;
            assert_eq!(inventory(&changed), 0, "word {index}");
        }
    }

    #[test]
    fn accepts_row_header_records_only_inside_the_units() {
        let record = row_header_words(&[(0x008f, values(17, &[]))]);
        assert_eq!(super::row_header_record_end(&record, 0), Some(29));
        for end in 0..record.len() {
            assert_eq!(super::row_header_record_end(&record[..end], 0), None);
        }
        // The shortest accepted record has 13 words.
        let shortest = row_header_words(&[(0x008f, vec![0])]);
        assert_eq!(shortest.len(), 13);
        assert_eq!(super::row_header_record_end(&shortest, 0), Some(13));
        assert_eq!(
            super::row_header_record_end(&row_header_words(&[(0x008f, vec![])]), 0),
            None
        );
    }

    fn extend_units(bytes: &mut Vec<u8>, units: &[u16]) {
        for unit in units {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
    }

    #[test]
    fn parses_raw_text_segment_format_without_paragraph_markers() {
        // SsmgV.01 w[9]=0x0001 + TextV.01 + length + raw UTF-16BE text (no 0x001f markers)
        // This matches the te.jtd format where text is stored directly in a TextV.01 segment.
        let text_content: Vec<u16> = "te\nsto\nて".encode_utf16().collect();
        let length = text_content.len() as u16;
        let mut payload: Vec<u8> = Vec::new();
        // SsmgV.01 header (10 words): magic + 4 header words + segment-count=1
        let header: &[u16] = &[
            0x5373, 0x6d67, 0x562e, 0x3031, 0x0000, 0x0001, 0x0000, 0x0100, 0x0000, 0x0001,
        ];
        for w in header {
            payload.extend_from_slice(&w.to_be_bytes());
        }
        // TextV.01 segment name: 8 ASCII bytes → 4 big-endian u16 words (0x5465 0x7874 0x562e 0x3031)
        for w in &[0x5465_u16, 0x7874, 0x562e, 0x3031] {
            payload.extend_from_slice(&w.to_be_bytes());
        }
        // Length field: word[14]=0x0000, word[15]=length (matches te.jtd layout)
        payload.extend_from_slice(&0x0000_u16.to_be_bytes());
        payload.extend_from_slice(&length.to_be_bytes());
        // Text content
        for w in &text_content {
            payload.extend_from_slice(&w.to_be_bytes());
        }

        let parsed = parse_document_text(&payload);
        let text = parsed.plain_text();
        assert!(text.contains("te"), "should contain 'te' but got: {text:?}");
        assert!(
            text.contains("sto"),
            "should contain 'sto' but got: {text:?}"
        );
        assert!(text.contains('て'), "should contain 'て' but got: {text:?}");
    }

    #[test]
    fn preserves_named_text_after_explicit_page_boundaries_without_unbounded_salvage() {
        let units = "PAGE-A\u{c}PAGE-B\u{c}PAGE-C"
            .encode_utf16()
            .collect::<Vec<_>>();
        let bytes = text_segment_fixture(&units, 1);
        assert_eq!(extract_document_text(&bytes), "PAGE-APAGE-BPAGE-C");
        let map = map_document_text(&bytes);
        assert_eq!(
            map.entries()
                .iter()
                .filter(|entry| entry.kind() == DocumentTextMapKind::TextRun)
                .map(|entry| entry.text())
                .collect::<Vec<_>>(),
            ["PAGE-A", "PAGE-B", "PAGE-C"]
        );
        assert_eq!(
            map.entries()
                .iter()
                .filter(|entry| entry.code() == Some(12))
                .count(),
            2
        );
        let mut unnamed = vec![0, 0x1f];
        for unit in units {
            unnamed.extend(unit.to_be_bytes());
        }
        assert_eq!(extract_document_text(&unnamed), "PAGE-A");
    }

    fn text_segment_fixture(content: &[u16], segment_count: u16) -> Vec<u8> {
        let mut bytes = b"SsmgV.01".to_vec();
        extend_units(&mut bytes, &[0, 1, 0, 0x0100, 0, segment_count]);
        bytes.extend_from_slice(b"TextV.01");
        bytes.extend_from_slice(&(content.len() as u32).to_be_bytes());
        extend_units(&mut bytes, content);
        bytes
    }

    #[test]
    fn preserves_initial_text_before_records_in_a_named_text_segment() {
        let mut content = "PAGE 01\n".encode_utf16().collect::<Vec<_>>();
        content.extend_from_slice(&[
            0x001c, 0x0030, 12, 0, 2, 24, 0x00ff, 0, 12, 0, 0x0030, 0x001f,
        ]);
        content.extend("CELL".encode_utf16());
        let bytes = text_segment_fixture(&content, 3);

        assert_eq!(extract_document_text(&bytes), "PAGE 01\nCELL");
        let map = map_document_text(&bytes);
        let title = &map.entries()[0];
        assert_eq!(title.kind(), DocumentTextMapKind::TextRun);
        assert_eq!(title.text(), "PAGE 01\n");
        assert_eq!((title.byte_start(), title.byte_end()), (32, 48));
        assert_eq!((title.unit_start(), title.unit_end()), (16, 24));
        let cell = map.entries().last().unwrap();
        assert_eq!(cell.text(), "CELL");
        assert_eq!((cell.unit_start(), cell.unit_end()), (36, 40));
    }

    #[test]
    fn excludes_style_tail_text_markers_after_the_declared_content() {
        let mut bytes = text_segment_fixture(&[0x001f, 0x0041], 2);
        extend_units(&mut bytes, &[0x001f, 0x0042]);

        assert_eq!(extract_document_text(&bytes), "A");
        let map = map_document_text(&bytes);
        assert_eq!(map.entries().len(), 1);
        assert_eq!(map.entries()[0].text(), "A");
        assert_eq!(map.entries()[0].unit_end(), 18);
    }

    #[test]
    fn maps_raw_text_and_uses_the_full_u32_content_length() {
        let content = vec![0x0041; 65_537];
        let bytes = text_segment_fixture(&content, 1);

        assert_eq!(extract_document_text(&bytes), "A".repeat(content.len()));
        let map = map_document_text(&bytes);
        assert_eq!(map.entries().len(), 1);
        assert_eq!(map.entries()[0].text().len(), content.len());
        assert_eq!(map.entries()[0].unit_start(), 16);
        assert_eq!(map.entries()[0].unit_end(), 16 + content.len());
    }

    #[test]
    fn bounds_empty_and_truncated_named_text_segments() {
        let mut empty = text_segment_fixture(&[], 2);
        extend_units(&mut empty, &[0x001f, 0x0041]);
        assert!(parse_document_text(&empty).elements().is_empty());
        assert!(map_document_text(&empty).entries().is_empty());

        let mut truncated = text_segment_fixture(&[0x0041, 0x0042], 2);
        truncated.truncate(truncated.len() - 1);
        assert_eq!(extract_document_text(&truncated), "A");
        let map = map_document_text(&truncated);
        assert_eq!(map.entries()[0].text(), "A");
        assert_eq!(map.entries()[0].unit_end(), 17);
    }

    #[test]
    fn preserves_fragment_recovery_beyond_an_untrusted_logical_length() {
        let mut bytes = text_segment_fixture(&[0x001f, 0x0041], 2);
        extend_units(&mut bytes, &[0x001c, 0x001f, 0x0042]);

        // Logical streams obey the length, but physical-file salvage cannot
        // assume that the scanned bytes form a contiguous logical stream.
        assert_eq!(extract_document_text(&bytes), "A");
        let recovered = super::embedded_document_text(&bytes).unwrap();
        assert_eq!(recovered.text(), "AB");
        assert_eq!(recovered.source_name(), EMBEDDED_DOCUMENT_TEXT_PATH);
        assert_eq!(recovered.bytes(), bytes);
    }

    #[test]
    fn preserves_supplementary_characters_and_utf16_ranges_in_body_text() {
        let content = "A𠮷B\n".encode_utf16().collect::<Vec<_>>();
        let bytes = text_segment_fixture(&content, 2);

        assert_eq!(extract_document_text(&bytes), "A𠮷B\n");
        let map = map_document_text(&bytes);
        assert_eq!(map.entries().len(), 1);
        let entry = &map.entries()[0];
        assert_eq!(entry.text(), "A𠮷B\n");
        assert_eq!((entry.unit_start(), entry.unit_end()), (16, 21));
        assert_eq!((entry.byte_start(), entry.byte_end()), (32, 42));
    }

    #[test]
    fn preserves_supplementary_characters_in_visible_and_skipped_inline_text() {
        let mut content = vec![0x001c, 1, 7, 0, 0, 3, 0x001d];
        content.extend("𠮷野".encode_utf16());
        content.extend_from_slice(&[0x001e, 0x001c, 1, 7, 0, 1, 0x0082, 0x001d]);
        content.extend("𠮷よし".encode_utf16());
        content.push(0x001e);
        let bytes = text_segment_fixture(&content, 2);

        let parsed = parse_document_text(&bytes);
        assert_eq!(parsed.plain_text(), "𠮷野");
        let skipped = parsed
            .elements()
            .iter()
            .find_map(|element| match element {
                DocumentTextElement::SkippedInlineText(segment) => Some(segment),
                _ => None,
            })
            .unwrap();
        assert_eq!(skipped.text(), "𠮷よし");
        assert!(
            skipped
                .raw_bytes()
                .windows(4)
                .any(|bytes| bytes == [0xd8, 0x42, 0xdf, 0xb7])
        );
        let map = map_document_text(&bytes);
        let visible = map
            .entries()
            .iter()
            .find(|entry| entry.kind() == DocumentTextMapKind::InlineText)
            .unwrap();
        assert_eq!(visible.text(), "𠮷野");
        let skipped_map = map
            .entries()
            .iter()
            .find(|entry| entry.kind() == DocumentTextMapKind::SkippedInlineText)
            .unwrap();
        assert_eq!(skipped_map.text(), skipped.text());
    }

    #[test]
    fn does_not_join_surrogate_pairs_across_the_text_segment_boundary() {
        let mut bytes = text_segment_fixture(&[0x0041, 0xd842], 2);
        extend_units(&mut bytes, &[0xdfb7, 0x0042]);

        assert_eq!(extract_document_text(&bytes), "A");
        let map = map_document_text(&bytes);
        assert_eq!(map.entries()[0].text(), "A");
        assert_eq!(map.entries()[1].code(), Some(0xd842));
        assert_eq!(map.entries()[1].unit_end(), 18);
    }

    #[test]
    fn parses_row_header_inventory_as_state_run_pairs() {
        let payload = row_header_record_bytes(
            [0x0000, 0x008f, 0x0011, 0x0118, 0x0000, 0x0050],
            &[
                0x0008, 0x0003, 0x0013, 0x0000, 0x0000, 0x0046, 0x0013, 0x0000, 0x0000, 0x0017,
                0x0021, 0x0000, 0x0000, 0x0060, 0xffff, 0x0000,
            ],
        );

        let records = parse_document_text_row_headers(&payload);

        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record.source_span().unit_start(), 0);
        assert_eq!(record.source_span().byte_start(), 0);
        assert_eq!(record.total_len_words(), 29);
        assert_eq!(record.fixed_fields().subtype(), 0x008f);
        assert_eq!(record.fixed_fields().grid_extent(), 0x0118);
        assert_eq!(
            record.fixed_fields().raw_words(),
            &[0x0000, 0x008f, 0x0011, 0x0118, 0x0000, 0x0050]
        );
        assert_eq!(
            record.raw_payload_words(),
            &[
                0x0008, 0x0003, 0x0013, 0x0000, 0x0000, 0x0046, 0x0013, 0x0000, 0x0000, 0x0017,
                0x0021, 0x0000, 0x0000, 0x0060, 0xffff, 0x0000,
            ]
        );
        assert_eq!(
            record
                .pairs()
                .iter()
                .map(|pair| (pair.state_code(), pair.run_length()))
                .collect::<Vec<_>>(),
            vec![
                (0x0008, 0x0003),
                (0x0013, 0x0000),
                (0x0000, 0x0046),
                (0x0013, 0x0000),
                (0x0000, 0x0017),
                (0x0021, 0x0000),
                (0x0000, 0x0060),
            ]
        );
        assert_eq!(record.raw_tail_words(), &[0xffff, 0x0000]);
        assert!(!record.tail_truncated());
        assert!(record.geometry_complete());
        assert_eq!(record.pairs()[0].start_unit(), 81);
        assert_eq!(record.pairs()[0].end_unit(), 84);
        assert_eq!(
            record.pairs()[0].classification(),
            DocumentTextRowHeaderPairClassification::NonBlankRun
        );
        assert_eq!(record.pairs()[1].start_unit(), 85);
        assert_eq!(record.pairs()[1].end_unit(), 85);
        assert_eq!(
            record.pairs()[1].classification(),
            DocumentTextRowHeaderPairClassification::Junction
        );
        assert_eq!(record.pairs()[2].start_unit(), 86);
        assert_eq!(record.pairs()[2].end_unit(), 156);
        assert_eq!(
            record.pairs()[2].classification(),
            DocumentTextRowHeaderPairClassification::BlankRun
        );
        assert!(
            record
                .pairs()
                .iter()
                .all(DocumentTextRowHeaderPair::geometry_complete)
        );
    }

    #[test]
    fn preserves_odd_row_header_tail_words_losslessly() {
        let odd_payload = row_header_record_bytes(
            [0x0000, 0x008f, 0x000f, 0x0118, 0x0000, 0x0020],
            &[0x0023, 0x0000, 0x0000, 0x0020, 0x7777],
        );

        let records = parse_document_text_row_headers(&odd_payload);

        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(
            record
                .pairs()
                .iter()
                .map(|pair| (pair.state_code(), pair.run_length()))
                .collect::<Vec<_>>(),
            vec![(0x0023, 0x0000), (0x0000, 0x0020)]
        );
        assert_eq!(record.raw_tail_words(), &[0x7777]);
        assert!(record.tail_truncated());
        assert!(!record.geometry_complete());
    }

    #[test]
    #[ignore = "requires local shanai_lan sample"]
    fn inventories_shanai_lan_row_headers_from_local_sample() {
        let path = repo_root()
            .join("rjtd-testdata/local-samples")
            .join("ichitaro-20030315134715-success-001-success_data-shanai_lan.jtd");
        let bytes = std::fs::read(&path).expect("read local shanai_lan sample");
        let payload = read_document_text_payload(&bytes).expect("read DocumentText payload");

        let records = parse_document_text_row_headers(payload.bytes());

        let g21 = records
            .iter()
            .find(|record| record.source_span().unit_start() == 3989)
            .expect("g21 row header at unit 3989");
        assert_eq!(g21.fixed_fields().subtype(), 0x008f);
        assert_eq!(g21.fixed_fields().grid_extent(), 280);
        assert_eq!(
            g21.pairs()
                .iter()
                .map(|pair| (pair.state_code(), pair.run_length()))
                .collect::<Vec<_>>(),
            vec![
                (0x0023, 0x0000),
                (0x0000, 0x0020),
                (0x0023, 0x0000),
                (0x0000, 0x0023),
                (0x0013, 0x0000),
                (0x0000, 0x0003),
                (0x002b, 0x0000),
                (0x0008, 0x001a),
                (0x0000, 0x0026),
                (0x0013, 0x0000),
                (0x0000, 0x0017),
                (0x0023, 0x0000),
                (0x0000, 0x0060),
            ]
        );
        assert_eq!(g21.raw_tail_words(), &[0xffff, 0x0000]);
        assert!(g21.geometry_complete());
        assert_eq!(g21.pairs()[6].start_unit(), 90);
        assert_eq!(g21.pairs()[6].end_unit(), 90);
        assert_eq!(g21.pairs()[7].start_unit(), 91);
        assert_eq!(g21.pairs()[7].end_unit(), 117);
        assert_eq!(
            g21.pairs()[7].classification(),
            DocumentTextRowHeaderPairClassification::NonBlankRun
        );

        let g31 = records
            .iter()
            .find(|record| record.source_span().unit_start() == 5537)
            .expect("g31 row header at unit 5537");
        assert_eq!(g31.fixed_fields().subtype(), 0x008f);
        assert_eq!(g31.fixed_fields().w8(), 80);
        assert_eq!(
            g31.pairs()
                .iter()
                .map(|pair| (pair.state_code(), pair.run_length()))
                .collect::<Vec<_>>(),
            vec![
                (0x0008, 0x0003),
                (0x0013, 0x0000),
                (0x0000, 0x0046),
                (0x0013, 0x0000),
                (0x0000, 0x0017),
                (0x0021, 0x0000),
                (0x0000, 0x0060),
            ]
        );
        assert_eq!(g31.raw_tail_words(), &[0xffff, 0x0000]);
        assert!(g31.geometry_complete());
        assert_eq!(g31.pairs()[0].start_unit(), 81);
        assert_eq!(g31.pairs()[0].end_unit(), 84);
        assert_eq!(g31.pairs()[1].start_unit(), 85);
        assert_eq!(g31.pairs()[1].end_unit(), 85);
        assert_eq!(g31.pairs()[2].start_unit(), 86);
        assert_eq!(g31.pairs()[2].end_unit(), 156);
    }

    fn row_header_record_bytes(fixed_words: [u16; 6], payload_words: &[u16]) -> Vec<u8> {
        let total_len_words = (3 + fixed_words.len() + payload_words.len() + 4) as u16;
        let mut words = vec![0x001c, 0x0010, total_len_words];
        words.extend_from_slice(&fixed_words);
        words.extend_from_slice(payload_words);
        words.extend_from_slice(&[total_len_words, 0x0000, 0x0010, 0x001f]);
        units_to_be_bytes(&words)
    }

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|path| path.parent())
            .and_then(|path| path.parent())
            .expect("repo root")
            .to_path_buf()
    }

    fn cfb_with_stream(path: &str, payload: &[u8]) -> Vec<u8> {
        let mut compound = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        compound
            .create_stream(path)
            .unwrap()
            .write_all(payload)
            .unwrap();
        compound.into_inner().into_inner()
    }
}
