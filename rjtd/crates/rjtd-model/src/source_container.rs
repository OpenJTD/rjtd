//! Immutable load-time CFB evidence, separate from interpretation and editing.

use std::{fmt, sync::Arc};

use rjtd_core::Result;
use rjtd_core::container::{
    CfbDirectoryEntry, CfbStreamSnapshot, inspect_cfb_directory, read_cfb_stream_by_id_with_limit,
};

/// How an original container was reached during loading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceContainerOrigin {
    Input,
    Decompressed {
        /// Index in the owning document's `source_containers` list.
        parent_container_index: usize,
        stream_path: String,
    },
}

/// Exact original CFB bytes, including uninterpreted streams and storage metadata.
///
/// This is load-time evidence, not a serialization of the edited document. Clones
/// share immutable bytes so application snapshots do not copy the source archive.
/// Directory paths are diagnostic reconstructions; use directory IDs for lookup.
#[derive(Clone, PartialEq, Eq)]
pub struct SourceContainer {
    origin: SourceContainerOrigin,
    bytes: Arc<Vec<u8>>,
}

impl SourceContainer {
    pub(crate) fn new(origin: SourceContainerOrigin, bytes: Vec<u8>) -> Self {
        Self {
            origin,
            bytes: Arc::new(bytes),
        }
    }

    pub fn origin(&self) -> &SourceContainerOrigin {
        &self.origin
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes.as_slice()
    }

    /// Inspects every physical directory slot, including unreachable entries.
    pub fn directory_entries(&self) -> Result<Vec<CfbDirectoryEntry>> {
        inspect_cfb_directory(self.bytes())
    }

    /// Recovers logical stream bytes with an explicit per-read allocation limit.
    /// An incomplete chain is reported in the returned snapshot, never padded.
    pub fn read_stream_with_limit(
        &self,
        directory_id: usize,
        max_bytes: usize,
    ) -> Result<CfbStreamSnapshot> {
        read_cfb_stream_by_id_with_limit(self.bytes(), directory_id, max_bytes)
    }
}

impl fmt::Debug for SourceContainer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceContainer")
            .field("origin", &self.origin)
            .field("byte_len", &self.bytes.len())
            .finish()
    }
}
