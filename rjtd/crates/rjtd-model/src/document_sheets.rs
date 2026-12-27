//! Source-level candidates for the document-sheet profile in OpenJTD RFC 0008.

use std::collections::BTreeMap;

use rjtd_core::container::{CfbDirectoryEntry, CfbDirectoryEntryKind, CfbStreamSnapshot};
use rjtd_core::document_text::{
    DOCUMENT_TEXT_PATH, document_sheet_suffix, extract_document_sheet_text,
    read_compressed_container_with_budget,
};
use rjtd_core::{Error, ParseLimits, ResourceBudget, Result};

use crate::{Document, SourceContainer};

const ITEM_INFO: &str = "/ObjectSheets/DocSheet/DocItemInfo";
const METADATA_PATHS: [&str; 4] = [
    "/ObjectSheets/SheetInfo",
    ITEM_INFO,
    "/ObjectSheets/DocSheet/DocItemInfo2",
    "/DocItemInfo",
];

// Includes the four unknown leading bytes, name length, ID, and 26-byte tail.
const MIN_ITEM_BYTES: usize = 38;

/// Sheet bodies and metadata streams observed in the original CFB archives.
#[derive(Debug, Default)]
pub struct DocumentSheetInventory<'a> {
    pub sheets: Vec<DocumentSheetCandidate<'a>>,
    pub metadata_streams: Vec<SheetMetadataStream>,
}

/// Location of an observed metadata stream, available for raw inspection.
#[derive(Debug, PartialEq, Eq)]
pub struct SheetMetadataStream {
    pub container_index: usize,
    pub directory_id: usize,
    pub path: String,
}

/// A root body or a body directly beneath an observed DOCS_ storage.
/// A stored name is available only for an unambiguous nested DocItemInfo match.
#[derive(Debug)]
pub struct DocumentSheetCandidate<'a> {
    container: &'a SourceContainer,
    body: CfbDirectoryEntry,
    container_index: usize,
    storage_id_candidate: Option<u32>,
    name_candidate: Option<String>,
    limits: ParseLimits,
}

impl DocumentSheetCandidate<'_> {
    pub fn container_index(&self) -> usize {
        self.container_index
    }

    /// Physical directory evidence for this body in the indicated source container.
    pub fn body(&self) -> &CfbDirectoryEntry {
        &self.body
    }

    /// ID suggested by the decimal, zero-padded DOCS_ naming profile.
    pub fn storage_id_candidate(&self) -> Option<u32> {
        self.storage_id_candidate
    }

    pub fn name_candidate(&self) -> Option<&str> {
        self.name_candidate.as_deref()
    }

    /// Reads the named TextV.01 body from this exact source. It leaves root and
    /// sibling streams out of the operation and rejects ambiguous content framing.
    pub fn plain_text(&self) -> Result<String> {
        let snapshot = read_complete_stream(
            self.container,
            &self.body,
            &mut self.limits.resource_budget(),
        )?;
        extract_document_sheet_text(snapshot.bytes())
    }
}

impl Document {
    /// Open the original containers for explicit sheet inventory and extraction.
    /// No primary body, page layout or UI order is selected. This also works
    /// when several nested bodies exist and the root stream is absent.
    pub fn open_sheet_archive_with_limits(data: &[u8], limits: ParseLimits) -> Result<Self> {
        let mut budget = limits.resource_budget();
        budget.check_input_size(data.len())?;
        crate::reserve_and_verify_cfb_streams(data, &mut budget)?;
        let entries = rjtd_core::container::inspect_cfb_directory(data)?;
        let has_root = entries.iter().any(|e| {
            e.kind() == CfbDirectoryEntryKind::Stream && e.path() == Some(DOCUMENT_TEXT_PATH)
        });
        let inner = if has_root {
            None
        } else {
            read_compressed_container_with_budget(data, budget.decompression_budget_mut())?
        };
        if let Some(bytes) = &inner {
            crate::reserve_and_verify_cfb_streams(bytes, &mut budget)?;
        }
        let mut doc = Self::default();
        doc.retain_original_containers(data, inner);
        Ok(doc)
    }

    /// Discovers source bodies without inferring UI order or adding them to the
    /// primary document text. Entries are ordered by container and CFB path.
    pub fn document_sheets(&self) -> Result<DocumentSheetInventory<'_>> {
        self.document_sheets_with_limits(ParseLimits::DEFAULT)
    }

    pub fn document_sheets_with_limits(
        &self,
        limits: ParseLimits,
    ) -> Result<DocumentSheetInventory<'_>> {
        let mut inventory = DocumentSheetInventory::default();
        let mut budget = limits.resource_budget();
        for (container_index, container) in self.source_containers().iter().enumerate() {
            let entries = container.directory_entries()?;
            let mut streams = BTreeMap::new();
            for entry in entries
                .iter()
                .filter(|entry| entry.kind() == CfbDirectoryEntryKind::Stream)
            {
                let Some(path) = entry.path() else { continue };
                if path != DOCUMENT_TEXT_PATH
                    && !METADATA_PATHS.contains(&path)
                    && document_sheet_suffix(path).is_none()
                {
                    continue;
                }
                if streams.insert(path, entry).is_some() {
                    return Err(Error::InvalidData(format!("ambiguous sheet stream {path}")));
                }
            }

            let item_info = streams.get(ITEM_INFO).copied();
            for path in METADATA_PATHS {
                if let Some(entry) = streams.remove(path) {
                    inventory.metadata_streams.push(SheetMetadataStream {
                        container_index,
                        directory_id: entry.id(),
                        path: path.into(),
                    });
                }
            }

            // Only the nested profile has record evidence. Keep the root path
            // visible in the inventory without substituting it for that profile.
            let names = if let Some(entry) = item_info {
                let stream = read_complete_stream(container, entry, &mut budget)?;
                parse_item_names(stream.bytes(), &mut budget)?
            } else {
                BTreeMap::new()
            };

            inventory
                .sheets
                .extend(streams.into_iter().map(|(path, body)| {
                    let storage_id_candidate = document_sheet_suffix(path).and_then(|suffix| {
                        let id = suffix.parse::<u32>().ok()?;
                        (format!("{id:04}") == suffix).then_some(id)
                    });
                    DocumentSheetCandidate {
                        container,
                        body: body.clone(),
                        container_index,
                        storage_id_candidate,
                        name_candidate: storage_id_candidate.and_then(|id| names.get(&id).cloned()),
                        limits,
                    }
                }));
        }
        Ok(inventory)
    }
}

fn read_complete_stream(
    container: &SourceContainer,
    entry: &CfbDirectoryEntry,
    budget: &mut ResourceBudget,
) -> Result<CfbStreamSnapshot> {
    let size = usize::try_from(entry.size())
        .map_err(|_| Error::InvalidData("sheet stream size exceeds platform range".into()))?;
    budget.reserve_streams(1, size)?;
    let stream = container.read_stream_with_limit(entry.id(), size)?;
    if !stream.is_complete() {
        return Err(Error::InvalidData(format!(
            "incomplete sheet stream {}",
            entry.path().unwrap_or(entry.name())
        )));
    }
    Ok(stream)
}

fn parse_item_names(data: &[u8], budget: &mut ResourceBudget) -> Result<BTreeMap<u32, String>> {
    const BAD_ITEM: &str = "malformed nested DocItemInfo record";
    let (count, mut items) =
        take_le_word(data).ok_or_else(|| Error::InvalidData(BAD_ITEM.into()))?;
    if (count as usize) > items.len() / MIN_ITEM_BYTES {
        return Err(Error::InvalidData(BAD_ITEM.into()));
    }
    let mut names = BTreeMap::new();
    for _ in 0..count {
        let record_len = items.len();
        let (units, after_length) = items
            .get(4..)
            .and_then(take_le_word)
            .ok_or_else(|| Error::InvalidData(BAD_ITEM.into()))?;
        let byte_len = (units as usize)
            .checked_mul(2)
            .ok_or_else(|| Error::InvalidData(BAD_ITEM.into()))?;
        let (raw_name, id_and_tail) = after_length
            .split_at_checked(byte_len)
            .ok_or_else(|| Error::InvalidData(BAD_ITEM.into()))?;
        let (id, tail) =
            take_le_word(id_and_tail).ok_or_else(|| Error::InvalidData(BAD_ITEM.into()))?;
        items = tail
            .get(26..)
            .ok_or_else(|| Error::InvalidData(BAD_ITEM.into()))?;
        budget.reserve_record(record_len - items.len())?;
        let units = raw_name
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect::<Vec<_>>();
        let name = String::from_utf16(&units)
            .map_err(|_| Error::InvalidData("invalid UTF-16 in nested DocItemInfo name".into()))?;
        if names.insert(id, name).is_some() {
            return Err(Error::InvalidData(format!(
                "duplicate DocItemInfo storage ID {id}"
            )));
        }
    }
    Ok(names)
}

fn take_le_word(data: &[u8]) -> Option<(u32, &[u8])> {
    let (bytes, rest) = data.split_first_chunk::<4>()?;
    Some((u32::from_le_bytes(*bytes), rest))
}
