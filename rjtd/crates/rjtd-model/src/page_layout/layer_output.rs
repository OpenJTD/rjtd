use crate::{PageLayerTextFragment, push_page_layer_text_source_json};

/// The background is leaf zero in both outputs. The replay plan describes
/// only fallback paint operations, but its paths must index the full tree.
pub(crate) enum PageLayerOutput {
    Tree {
        json: String,
        sources: Vec<String>,
    },
    Replay {
        mode: &'static str,
        next_leaf: usize,
        next_source: usize,
        runs: Vec<(usize, usize)>,
    },
}

impl PageLayerOutput {
    pub(crate) fn replay(mode: &'static str) -> Self {
        Self::Replay {
            mode,
            next_leaf: 1,
            next_source: 0,
            runs: Vec::new(),
        }
    }

    /// A diagnostic or native leaf takes a path, even if replay skips it.
    pub(crate) fn push(&mut self, write: impl FnOnce(&mut String)) {
        match self {
            Self::Tree { json, .. } => {
                json.push(',');
                write(json);
            }
            Self::Replay { next_leaf, .. } => *next_leaf += 1,
        }
    }

    /// Text owned by a cell can have a source ID without a fallback leaf.
    pub(crate) fn push_source(&mut self, fragment: &PageLayerTextFragment) -> usize {
        match self {
            Self::Tree { sources, .. } => {
                let id = sources.len();
                push_page_layer_text_source_json(sources, id, fragment);
                id
            }
            Self::Replay { next_source, .. } => {
                let id = *next_source;
                *next_source += 1;
                id
            }
        }
    }

    pub(super) fn fallback_text(&mut self, source_id: usize) -> Option<&mut String> {
        match self {
            Self::Tree { json, .. } => {
                json.push(',');
                Some(json)
            }
            Self::Replay {
                next_leaf, runs, ..
            } => {
                runs.push((*next_leaf, source_id));
                *next_leaf += 1;
                None
            }
        }
    }
}
