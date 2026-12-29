use std::collections::HashSet;
use std::sync::OnceLock;

use crate::compressed_document::{
    decompress_just_compressed_document_with_budget, is_just_compressed_document,
};
use crate::container::{
    CfbDirectoryEntry, CfbDirectoryEntryKind, inspect_cfb_directory, read_cfb_stream,
    read_cfb_stream_by_id_with_limit,
};
use crate::{DecompressionBudget, Error, ParseLimits, Result};

mod records;
mod row_headers;
mod scanner;
pub use scanner::is_ruby_selector_pair;
mod segments;
mod write;
pub use segments::{
    document_text_qlst_spans, layout_box_text_spans, page_layout_style_offsets,
    text_layout_style_offsets,
};
pub use write::{
    DocumentTextEdit, JtdAfterSpace, JtdAlignment, JtdCellSpec, JtdCharacterEdit,
    JtdCharacterProperties, JtdCharacterStyle, JtdColor, JtdControlEdit, JtdFace, JtdField,
    JtdFieldEdit, JtdLineSpacing, JtdParagraphFormat, JtdPictureMarker, JtdReading, JtdRulePreset,
    JtdScript, JtdTableCellSource, JtdTablePaint, JtdTableRowSource, JtdTableSource, JtdTableSpec,
    RewrittenDocumentText, bind_footnote_marker, create_document_text, create_footnote_streams,
    create_table_document_text, read_table_paint, read_table_sources, restyle_document_text,
    restyle_document_text_ranges, restyle_table_paint, rewrite_document_controls,
    rewrite_document_text, rewrite_field_caches, rewrite_picture_markers,
    rewrite_table_document_text,
};
mod style_runs;

pub use records::{DocumentTextRecord, RowHeaderIssue, RowHeaderValidation};

pub use row_headers::{
    DocumentTextRowHeaderFixedFields, DocumentTextRowHeaderPair,
    DocumentTextRowHeaderPairClassification, DocumentTextRowHeaderRecord,
    map_document_text_with_row_headers, parse_document_text_row_headers,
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
        self.elements
            .iter()
            .map(DocumentTextElement::visible_text)
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentTextElement {
    TextRun(String),
    InlineText(InlineTextSegment),
    SkippedInlineText(SkippedInlineTextSegment),
    ControlBoundary(DocumentTextControl),
}

impl DocumentTextElement {
    fn visible_text(&self) -> &str {
        match self {
            Self::TextRun(text) => text,
            Self::InlineText(segment) => segment.text(),
            Self::SkippedInlineText(_) | Self::ControlBoundary(_) => "",
        }
    }

    fn is_token(&self) -> bool {
        !matches!(self, Self::InlineText(segment) if segment.text().is_empty())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentTextMap {
    entries: Vec<DocumentTextMapEntry>,
    records: Vec<DocumentTextRecord>,
    content_span: Option<DocumentTextSourceSpan>,
    status: scanner::ScanStatus,
    // Empty for the usual case where every element has a single physical
    // range and logical order already agrees with stream order.
    order: Vec<LogicalItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LogicalItem {
    Entry(usize),
    Split(Box<(DocumentTextElement, Vec<DocumentTextSourceSpan>)>),
}

/// Exact storage of a logical token. Fragments are in reading order, with
/// style tails, intervening allocations and padding excluded.
#[derive(Debug, Clone, Copy)]
pub enum DocumentTextMapSource<'a> {
    Contiguous(&'a DocumentTextMapEntry),
    Fragmented(&'a [DocumentTextSourceSpan]),
}

impl DocumentTextMap {
    /// A damaged QLST allocation prevents even marker-based text recovery.
    pub fn invalid_qlst_allocation(&self) -> bool {
        self.status == scanner::ScanStatus::InvalidAllocation
    }

    /// Non-inline metadata frames seen by the text scanner, in source order.
    /// Includes leading records that have no corresponding text control.
    pub fn records(&self) -> &[DocumentTextRecord] {
        &self.records
    }

    /// Single-range entries in physical order for source inspection and edits.
    /// Use [Self::logical_entries] to include split values in reading order.
    pub fn entries(&self) -> &[DocumentTextMapEntry] {
        &self.entries
    }

    /// Whether a projection using only ordered single ranges sees every token
    /// in reading order. A split or interleaved body needs the logical view.
    pub fn has_linear_source_order(&self) -> bool {
        self.order.is_empty()
    }

    /// All mapped elements in reading order, including empty inline values.
    pub fn logical_entries(
        &self,
    ) -> impl Iterator<Item = (&DocumentTextElement, DocumentTextMapSource<'_>)> {
        let count = if self.order.is_empty() {
            self.entries.len()
        } else {
            self.order.len()
        };
        (0..count).map(|i| {
            let entry = match self.order.get(i) {
                None => &self.entries[i],
                Some(LogicalItem::Entry(index)) => &self.entries[*index],
                Some(LogicalItem::Split(value)) => {
                    return (&value.0, DocumentTextMapSource::Fragmented(&value.1));
                }
            };
            (&entry.element, DocumentTextMapSource::Contiguous(entry))
        })
    }

    fn push(&mut self, element: DocumentTextElement, spans: &[DocumentTextSourceSpan]) {
        if let [span] = spans {
            if !self.order.is_empty() {
                self.order.push(LogicalItem::Entry(self.entries.len()));
            }
            self.entries.push(DocumentTextMapEntry {
                unit_start: span.unit_start(),
                unit_end: span.unit_end(),
                element,
            });
        } else {
            debug_assert!(spans.len() > 1);
            self.ensure_order();
            self.order
                .push(LogicalItem::Split(Box::new((element, spans.to_vec()))));
        }
    }

    fn ensure_order(&mut self) {
        if self.order.is_empty() {
            self.order
                .extend((0..self.entries.len()).map(LogicalItem::Entry));
        }
    }

    fn sort_physical_entries(&mut self) {
        if self.entries.is_sorted_by_key(|entry| entry.unit_start) {
            return;
        }
        self.ensure_order();
        // Every entry has a unique physical opener. Keep only those offsets
        // while sorting, not a second copy of the entire token array.
        let starts: Vec<_> = self.entries.iter().map(|entry| entry.unit_start).collect();
        self.entries.sort_unstable_by_key(|entry| entry.unit_start);
        for item in &mut self.order {
            if let LogicalItem::Entry(index) = item {
                let start = starts[*index];
                *index = self.entries.partition_point(|e| e.unit_start < start);
            }
        }
    }

    /// The declared content boundary, when a named TextV.01 payload is present.
    pub fn content_span(&self) -> Option<DocumentTextSourceSpan> {
        self.content_span
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentTextMapEntry {
    unit_start: usize,
    unit_end: usize,
    element: DocumentTextElement,
}

impl DocumentTextMapEntry {
    pub fn byte_start(&self) -> usize {
        self.unit_start * 2
    }

    pub fn byte_end(&self) -> usize {
        self.unit_end * 2
    }

    pub fn unit_start(&self) -> usize {
        self.unit_start
    }

    pub fn unit_end(&self) -> usize {
        self.unit_end
    }

    pub fn kind(&self) -> DocumentTextMapKind {
        match self.element {
            DocumentTextElement::TextRun(_) => DocumentTextMapKind::TextRun,
            DocumentTextElement::InlineText(_) => DocumentTextMapKind::InlineText,
            DocumentTextElement::SkippedInlineText(_) => DocumentTextMapKind::SkippedInlineText,
            DocumentTextElement::ControlBoundary(_) => DocumentTextMapKind::ControlBoundary,
        }
    }

    pub fn selector(&self) -> Option<u16> {
        match &self.element {
            DocumentTextElement::InlineText(segment) => Some(segment.selector()),
            DocumentTextElement::SkippedInlineText(segment) => segment.selector(),
            _ => None,
        }
    }

    pub fn code(&self) -> Option<u16> {
        match &self.element {
            DocumentTextElement::ControlBoundary(control) => Some(control.code()),
            _ => None,
        }
    }

    pub fn text(&self) -> &str {
        match &self.element {
            DocumentTextElement::TextRun(text) => text,
            DocumentTextElement::InlineText(segment) => segment.text(),
            DocumentTextElement::SkippedInlineText(segment) => segment.text(),
            DocumentTextElement::ControlBoundary(_) => "",
        }
    }

    pub fn contains_byte_offset(&self, offset: usize) -> bool {
        self.contains_unit_offset(offset / 2)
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
    terminated: bool,
    ruby_annotation: Option<u16>,
}

impl InlineTextSegment {
    /// True if the closing marker was present before the next record or extent.
    pub fn is_terminated(&self) -> bool {
        self.terminated
    }

    /// Selector of an adjacent, delimited reading in an observed ruby pair.
    pub fn ruby_annotation_selector(&self) -> Option<u16> {
        self.ruby_annotation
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

#[derive(Debug, Clone)]
pub struct DocumentTextPayload {
    source_name: String,
    bytes: Vec<u8>,
    map: DocumentTextMap,
    // The public token-slice API needs a contiguous Vec. Most consumers use
    // mapped elements directly and never need a second copy of the strings.
    parsed_text: OnceLock<ParsedDocumentText>,
    text: String,
    decompressed_container: Option<Vec<u8>>,
}

// Reading a derived view must never change equality.
impl PartialEq for DocumentTextPayload {
    fn eq(&self, other: &Self) -> bool {
        self.source_name == other.source_name
            && self.bytes == other.bytes
            && self.text == other.text
            && self.decompressed_container == other.decompressed_container
    }
}

impl Eq for DocumentTextPayload {}

impl DocumentTextPayload {
    /// A single, fully allocated named body, including its Ssmg directory.
    /// A recovered text prefix cannot establish a final paragraph boundary.
    pub fn has_complete_named_body(&self) -> bool {
        has_named_text_segment(self.bytes())
            && matches!(
                segments::write::parts(self.bytes()),
                Ok((segments::write::Storage::Named, _))
            )
    }

    fn primary(bytes: Vec<u8>) -> Result<Self> {
        let payload = Self::new(bytes, None);
        if payload.map.invalid_qlst_allocation() {
            return Err(Error::InvalidData("invalid QLST storage allocation".into()));
        }
        Ok(payload)
    }

    fn new(bytes: Vec<u8>, recovered_text: Option<String>) -> Self {
        let map = map_document_text(&bytes);
        let (source_name, text) = match recovered_text {
            Some(text) => (EMBEDDED_DOCUMENT_TEXT_PATH, text),
            None => (
                DOCUMENT_TEXT_PATH,
                map.logical_entries()
                    .map(|(element, _)| element.visible_text())
                    .collect(),
            ),
        };
        Self {
            source_name: source_name.to_string(),
            bytes,
            map,
            parsed_text: OnceLock::new(),
            text,
            decompressed_container: None,
        }
    }

    /// Original source coordinates, including empty segments and opaque records.
    pub fn text_map(&self) -> &DocumentTextMap {
        &self.map
    }

    /// Parsed elements paired with their single source entry, if any.
    /// For split elements, [DocumentTextMap::logical_entries] retains all spans.
    /// Text recovered by cleaning and joining physical fragments is synthetic
    /// and cannot be assigned a position by matching its spelling.
    pub fn elements_with_source(
        &self,
    ) -> impl Iterator<Item = (&DocumentTextElement, Option<&DocumentTextMapEntry>)> {
        let recovered = self.source_name == EMBEDDED_DOCUMENT_TEXT_PATH;
        self.map
            .logical_entries()
            .take_while(move |_| !recovered)
            .filter(|(element, _)| element.is_token())
            .map(|(element, source)| {
                (
                    element,
                    match source {
                        DocumentTextMapSource::Contiguous(entry) => Some(entry),
                        DocumentTextMapSource::Fragmented(_) => None,
                    },
                )
            })
            .chain(
                recovered
                    .then(|| self.parsed_text().elements())
                    .into_iter()
                    .flatten()
                    .map(|element| (element, None)),
            )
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
        self.parsed_text.get_or_init(|| {
            if self.source_name == EMBEDDED_DOCUMENT_TEXT_PATH {
                return ParsedDocumentText::from_text(self.text.clone());
            }
            ParsedDocumentText::new(
                self.map
                    .logical_entries()
                    .filter(|(element, _)| element.is_token())
                    .map(|(element, _)| element.clone())
                    .collect(),
            )
        })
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
        Ok(stream) => DocumentTextPayload::primary(stream),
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
    let Some(inner_document) = read_compressed_container_with_budget(data, budget)? else {
        return match single_sheet_payload(data, budget)? {
            Some(payload) => Ok(payload),
            None => read_embedded_document_text(data),
        };
    };
    let mut payload = match read_cfb_stream(&inner_document, DOCUMENT_TEXT_PATH) {
        Ok(bytes) => DocumentTextPayload::primary(bytes)?,
        Err(error @ Error::NotFound(_)) => {
            single_sheet_payload(&inner_document, budget)?.ok_or(error)?
        }
        Err(error) => return Err(error),
    };
    payload.decompressed_container = Some(inner_document);
    Ok(payload)
}

/// Read a recognized compressed container without requiring a primary body.
/// Used by the model's sheet inventory with the same LH5 limits as text loading.
pub fn read_compressed_container_with_budget(
    data: &[u8],
    budget: &mut DecompressionBudget,
) -> Result<Option<Vec<u8>>> {
    budget.check_input_size(data.len())?;
    match read_cfb_stream(data, COMPRESSED_DOCUMENT_PATH) {
        Ok(stream) if is_just_compressed_document(&stream) => {
            decompress_just_compressed_document_with_budget(&stream, budget).map(Some)
        }
        Ok(_) | Err(Error::NotFound(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Candidate storage suffix only. Neither sheet order nor identity is implied.
pub fn document_sheet_suffix(path: &str) -> Option<&str> {
    let suffix = path
        .strip_prefix("/ObjectSheets/DocSheet/DOCS_")?
        .strip_suffix(DOCUMENT_TEXT_PATH)?;
    (!suffix.is_empty() && !suffix.contains('/')).then_some(suffix)
}

pub(crate) fn sheet_entries(data: &[u8]) -> Result<impl Iterator<Item = CfbDirectoryEntry>> {
    Ok(inspect_cfb_directory(data)?.into_iter().filter(|entry| {
        entry.kind() == CfbDirectoryEntryKind::Stream
            && entry.path().and_then(document_sheet_suffix).is_some()
    }))
}

fn single_sheet_payload(
    data: &[u8],
    budget: &DecompressionBudget,
) -> Result<Option<DocumentTextPayload>> {
    let mut sheets = sheet_entries(data)?;
    let Some(entry) = sheets.next() else {
        return Ok(None);
    };
    let path = entry
        .path()
        .ok_or(Error::Unsupported("missing sheet path"))?;
    let suffix = document_sheet_suffix(path).ok_or(Error::Unsupported("missing sheet suffix"))?;
    if sheets.next().is_some()
        || !suffix
            .parse::<u32>()
            .is_ok_and(|id| format!("{id:04}") == suffix)
    {
        return Err(Error::Unsupported(
            "no unique primary document body; select a sheet explicitly",
        ));
    }
    let size = usize::try_from(entry.size())
        .map_err(|_| Error::InvalidData("sheet stream size exceeds platform range".into()))?;
    budget.check_stream_size(size)?;
    let stream = read_cfb_stream_by_id_with_limit(data, entry.id(), size)?;
    if !stream.is_complete() {
        return Err(Error::InvalidData(format!(
            "incomplete sheet stream {path}"
        )));
    }
    sheet_text_range(stream.bytes())?;
    let mut payload = DocumentTextPayload::new(stream.bytes().to_vec(), None);
    payload.source_name = path.into();
    Ok(Some(payload))
}

pub fn has_embedded_document_text(data: &[u8]) -> bool {
    embedded_fragments(data).next().is_some()
}

fn read_embedded_document_text(data: &[u8]) -> Result<DocumentTextPayload> {
    embedded_document_text(data)
        .ok_or_else(|| Error::NotFound(format!("stream `{DOCUMENT_TEXT_PATH}`")))
}

/// Share the exact recovery criteria with detection, which only needs the
/// first usable fragment. Keep just one boundary ahead of the current one.
fn embedded_fragments(data: &[u8]) -> impl Iterator<Item = (&[u8], String)> {
    let mut offsets = data
        .windows(DOCUMENT_TEXT_MAGIC.len())
        .enumerate()
        .filter_map(|(offset, window)| (window == DOCUMENT_TEXT_MAGIC).then_some(offset))
        .peekable();
    std::iter::from_fn(move || {
        let start = offsets.next()?;
        let next = offsets.peek().copied().unwrap_or(data.len());
        let end = next.min(start.saturating_add(EMBEDDED_DOCUMENT_TEXT_MAX_SPAN));
        Some(&data[start..end])
    })
    .filter_map(|fragment| {
        // A physical-file fragment may cross sector or object boundaries. Its
        // declared logical length cannot safely truncate salvageable text.
        let range = text_segment_range(fragment).map(|range| range.start..fragment.len() / 2);
        let text = clean_embedded_text(&parse_document_text_range(fragment, range).plain_text());
        (!text.is_empty()).then_some((fragment, text))
    })
}

fn embedded_document_text(data: &[u8]) -> Option<DocumentTextPayload> {
    let mut seen = HashSet::new();
    let mut bytes = Vec::new();
    let mut recovered = String::new();
    for (fragment, text) in embedded_fragments(data) {
        if seen.contains(&text) {
            continue;
        }
        if !bytes.is_empty() {
            bytes.extend_from_slice(&[0, 0]);
            recovered.push('\n');
        }
        bytes.extend_from_slice(fragment);
        recovered.push_str(&text);
        seen.insert(text);
    }
    (!bytes.is_empty()).then(|| DocumentTextPayload::new(bytes, Some(recovered)))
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

pub fn extract_document_text(data: &[u8]) -> String {
    parse_document_text(data).plain_text()
}

const TEXT_SEGMENT_NAME: &[u8; 8] = b"TextV.01";
const CONTENT_UNIT_COUNT_OFFSET: usize = 28;
const CONTENT_START_BYTE: usize = CONTENT_UNIT_COUNT_OFFSET + 4;

fn declared_content_units(data: &[u8]) -> Option<u32> {
    let bytes = data.get(CONTENT_UNIT_COUNT_OFFSET..CONTENT_START_BYTE)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

fn has_named_text_segment(data: &[u8]) -> bool {
    data.starts_with(DOCUMENT_TEXT_MAGIC)
        && data.get(20..CONTENT_UNIT_COUNT_OFFSET) == Some(TEXT_SEGMENT_NAME)
}

/// Read one complete sheet body. Unlike marker-based fragment recovery,
/// sheet selection requires the entire declared extent in this stream.
pub fn extract_document_sheet_text(data: &[u8]) -> Result<String> {
    Ok(parse_document_text_range(data, Some(sheet_text_range(data)?)).plain_text())
}

fn sheet_text_range(data: &[u8]) -> Result<std::ops::Range<usize>> {
    if !has_named_text_segment(data) {
        return Err(Error::Unsupported(
            "sheet body without a named TextV.01 extent",
        ));
    }
    let range = declared_text_range(data)
        .ok_or_else(|| Error::InvalidData("truncated sheet body header".into()))?;
    if range.end > data.len() / 2 {
        return Err(Error::InvalidData(
            "truncated sheet body text extent".into(),
        ));
    }
    Ok(range)
}

fn declared_text_range(data: &[u8]) -> Option<std::ops::Range<usize>> {
    let start = CONTENT_START_BYTE / 2;
    let count = declared_content_units(data)? as usize;
    Some(start..start.saturating_add(count))
}

// Named TextV.01 content starts at unit 16 and may begin with visible text before
// any record marker. Its u32 length excludes the following style section.
// Older/fragment streams without this header retain marker-based recovery.
fn text_segment_range(data: &[u8]) -> Option<std::ops::Range<usize>> {
    if !has_named_text_segment(data) {
        return None;
    }
    let range = declared_text_range(data)?;
    Some(range.start..range.end.min(data.len() / 2))
}

pub fn parse_document_text(data: &[u8]) -> ParsedDocumentText {
    parse_document_text_range(data, text_segment_range(data))
}

fn parse_document_text_range(
    data: &[u8],
    range: Option<std::ops::Range<usize>>,
) -> ParsedDocumentText {
    let mut elements = Vec::new();
    scanner::scan(
        data,
        range,
        |element, _| {
            // Empty inline spans matter to the source map, but not to plain text.
            if element.is_token() {
                elements.push(element);
            }
        },
        |_| {},
    );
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
    let mut map = DocumentTextMap {
        content_span,
        ..Default::default()
    };
    let mut records = Vec::new();
    map.status = scanner::scan(
        data,
        range,
        |element, spans| map.push(element, spans),
        |record| records.push(record),
    );
    map.sort_physical_entries();
    records.sort_unstable_by_key(|record| record.source_span().unit_start());
    map.records = records;
    map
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
    fn payload_views_keep_repeated_text_bound_to_its_own_source() {
        let bytes =
            text_segment_fixture(&[65, 0x1c, 1, 7, 0, 0, 1, 0x1d, 0x1e, 5, 0, 1, 0x1f, 65], 2);
        let payload = super::DocumentTextPayload::new(bytes.clone(), None);
        let before = payload.clone();
        let starts = payload
            .elements_with_source()
            .filter_map(|(_, entry)| {
                let entry = entry.unwrap();
                (entry.kind() == DocumentTextMapKind::TextRun).then_some(entry.unit_start())
            })
            .collect::<Vec<_>>();
        assert_eq!(starts, [16, 29]);
        assert_eq!(payload.text(), "AA");
        assert_eq!(payload.parsed_text(), &parse_document_text(&bytes));
        assert_eq!(payload, before);
        let recovered = super::DocumentTextPayload::new(bytes, Some("A\nA".to_string()));
        assert!(
            recovered
                .elements_with_source()
                .all(|(_, source)| source.is_none())
        );
    }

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
    fn recovers_long_framed_ruby_without_consuming_the_following_run() {
        for n in [255, 256, 513, 10_000] {
            let base = "𠮷".repeat(n);
            let reading = "よ".repeat(n);
            let mut tail = ruby_tail(0x0888);
            tail.splice(11..13, reading.encode_utf16());
            let bytes = text_with_ruby_base(0x0009, &base, &tail);
            let map = map_document_text(&bytes);
            let annotation = map
                .entries()
                .iter()
                .find(|e| e.selector() == Some(0x0888))
                .unwrap();
            assert_eq!(annotation.text(), reading);
            assert_eq!(annotation.unit_end() - annotation.unit_start(), n + 2);
            assert_eq!(extract_document_text(&bytes), format!("一、{base}の授業"));
        }
    }

    #[test]
    fn a_bare_opener_cannot_consume_a_later_inline_record() {
        let words = [
            0x1d, 66, 0x1c, 1, 7, 0, 0, 3, 0x1d, 65, 0x1e, 5, 0, 1, 0x1f, 67,
        ];
        let data = text_segment_fixture(&words, 2);
        assert_eq!(extract_document_text(&data), "AC");
        assert!(matches!(
            parse_document_text(&data).elements()[0],
            DocumentTextElement::ControlBoundary(_)
        ));
    }

    #[test]
    fn a_partial_unicode_reading_does_not_promote_a_ruby_pair() {
        for damaged in [0xd800, 0xdc00, 0x0000, 0xffff] {
            let mut tail = ruby_tail(0x88);
            tail[12] = damaged;
            let raw = text_with_ruby_base(9, "𠮷\u{fe00}", &tail);
            let parsed = parse_document_text(&raw);
            assert_eq!(parsed.plain_text(), "一、𠮷\u{fe00}の授業");
            assert!(parsed.elements().iter().any(
                |e| matches!(e, DocumentTextElement::InlineText(s) if s.ruby_annotation_selector().is_none())
            ));
            assert!(parsed.elements().iter().any(
                |e| matches!(e, DocumentTextElement::SkippedInlineText(s) if s.raw_bytes().ends_with(&[damaged.to_be_bytes(), [0, 30]].concat()))
            ));
        }
    }

    #[test]
    fn identical_framed_inlines_have_distinct_source_offsets() {
        let pair = text_with_ruby_base(0x0011, "𠮷", &ruby_tail(0x90));
        let bytes = [pair.as_slice(), pair.as_slice()].concat();
        let map = map_document_text(&bytes);
        let entries = map
            .entries()
            .iter()
            .filter(|e| e.selector() == Some(0x11))
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries[1].unit_start() - entries[0].unit_start(),
            pair.len() / 2
        );
        assert_eq!(entries[0].unit_end() - entries[0].unit_start(), 4);
        assert_eq!(extract_document_text(&bytes), "一、𠮷の授業一、𠮷の授業");
    }

    #[test]
    fn truncated_inline_stops_before_the_next_record_and_never_pairs_across_it() {
        let mut units = vec![0x1c, 1, 7, 0, 0, 3, 0x1d, 65];
        units.extend(row_header_words(&[(0x24, vec![1])]));
        units.push(66);
        let bytes = text_segment_fixture(&units, 2);
        let map = map_document_text(&bytes);
        let inline = map
            .entries()
            .iter()
            .find(|e| e.selector() == Some(3))
            .unwrap();
        assert_eq!(inline.text(), "A");
        assert_eq!(
            inline.unit_end(),
            map.records()[0].source_span().unit_start()
        );
        let parsed = parse_document_text(&bytes);
        assert!(parsed.elements().iter().any(
            |e| matches!(e, DocumentTextElement::InlineText(v) if !v.is_terminated()
                && v.ruby_annotation_selector().is_none())
        ));
        assert_eq!(parsed.plain_text(), "AB");
    }

    #[test]
    fn long_unmatched_inline_cannot_borrow_a_later_terminator() {
        let mut units = vec![0x1c, 1, 7, 0, 0, 9, 0x1d];
        units.extend(std::iter::repeat_n(65, 400));
        units.extend([0x1f, 66, 0x1e]);
        units.extend(ruby_tail(0x88));
        let bytes = text_segment_fixture(&units, 2);
        assert_eq!(extract_document_text(&bytes), "B");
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
    fn recovers_unique_embedded_fragments_in_first_seen_order() {
        let fragment = |s: &str| {
            let mut bytes = b"SsmgV.01\0\x1f".to_vec();
            bytes.extend(s.encode_utf16().flat_map(u16::to_be_bytes));
            bytes
        };
        let mut input = fragment(" ");
        assert!(!super::has_embedded_document_text(&input));
        let mut expected = Vec::new();
        for i in (0..4096).rev() {
            let label = format!("行{i:04}");
            input.extend(fragment(&label));
            expected.push(label);
        }
        // The physical bytes differ but the cleaned values are already present.
        input.extend(fragment("行4095\r"));
        input.extend(fragment("行0000"));
        assert!(super::has_embedded_document_text(&input));
        let payload = super::embedded_document_text(&input).unwrap();
        assert_eq!(payload.text(), expected.join("\n"));
        assert!(payload.bytes().starts_with(&fragment("行4095")));
        assert!(payload.bytes().ends_with(&fragment("行0000")));
        assert_eq!(
            payload.bytes().len(),
            (fragment("行0000").len() + 2) * expected.len() - 2
        );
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
        // The inventory keeps framed records even when the item list is inconsistent.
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
        fn row_header_end(words: &[u16], start: usize) -> Option<usize> {
            let frame = super::DocumentTextRecord::at(&units_to_be_bytes(words), start)?;
            frame.row_header_validation()?;
            Some(frame.source_span().unit_end())
        }
        let record = row_header_words(&[(0x008f, values(17, &[]))]);
        assert_eq!(row_header_end(&record, 0), Some(29));
        for end in 0..record.len() {
            assert_eq!(row_header_end(&record[..end], 0), None);
        }
        // The shortest accepted record has 13 words.
        let shortest = row_header_words(&[(0x008f, vec![0])]);
        assert_eq!(shortest.len(), 13);
        assert_eq!(row_header_end(&shortest, 0), Some(13));
        assert_eq!(
            row_header_end(&row_header_words(&[(0x008f, vec![])]), 0),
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

    #[test]
    fn preserves_unframed_continuations_only_inside_bounded_text() {
        let units = [65, 0x10, 0xd83d, 0xde00, 0x10, 66];
        let mut data = text_segment_fixture(&units, 1);
        extend_units(&mut data, &[0x10, 67]);
        assert_eq!(extract_document_text(&data), "A😀B");
        let map = map_document_text(&data);
        assert_eq!(map.entries().len(), 5);
        assert_eq!(map.entries()[1].code(), Some(0x10));
        let run = &map.entries()[2];
        assert_eq!((run.unit_start(), run.unit_end()), (18, 20));
        assert_eq!(map.entries()[3].code(), Some(0x10));
        let mut raw = vec![0, 0x1f];
        extend_units(&mut raw, &units);
        assert_eq!(extract_document_text(&raw), "A");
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
    fn requires_a_complete_named_extent_for_sheet_text() {
        use super::extract_document_sheet_text;
        use crate::Error;
        let mut data = text_segment_fixture(&[65, 0x001f, 66], 2);
        extend_units(&mut data, &[0x001f, 67]);
        assert_eq!(extract_document_sheet_text(&data).unwrap(), "AB");
        assert!(matches!(
            extract_document_sheet_text(&data[..27]),
            Err(Error::Unsupported(_))
        ));
        assert!(matches!(
            extract_document_sheet_text(&data[..31]),
            Err(Error::InvalidData(_))
        ));
        data[28..32].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(matches!(
            extract_document_sheet_text(&data),
            Err(Error::InvalidData(_))
        ));
        assert_eq!(extract_document_text(&data), "ABC");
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
