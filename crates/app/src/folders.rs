//! Folders of music on this device: a source of kind `local`.

use std::path::{Path, PathBuf};

use rove_types::{RoveError, SourceId, StorageErrorKind};

use crate::session::Rove;
use crate::sources::NewSource;

pub(crate) const LOCAL: &str = "local";

/// What reading a folder found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FolderScan {
    pub tracks: usize,
    /// Files that look like music and could not be read.
    pub unreadable: usize,
}

/// The folder of a local source, from its settings.
pub(crate) fn root_of(config_json: &str) -> Option<PathBuf> {
    let config: serde_json::Value = serde_json::from_str(config_json).ok()?;
    Some(PathBuf::from(config.get("root")?.as_str()?))
}

impl Rove {
    /// Reads a folder of music into the library, adding it as a source if it is new. Reading it again brings in
    /// what was added and drops what was removed. It blocks for as long as that takes.
    pub fn add_music_folder(&self, root: &Path) -> Result<FolderScan, RoveError> {
        let text = root.to_str().ok_or(RoveError::InvalidInput {
            what: "folder name",
        })?;
        let known = self.sources()?.into_iter().find(|source| {
            source.kind == LOCAL && root_of(&source.config_json).as_deref() == Some(root)
        });
        let is_new = known.is_none();
        let id = match known {
            Some(source) => source.id,
            None => self.add_source(NewSource {
                kind: LOCAL.to_owned(),
                name: root.file_name().map_or_else(
                    || text.to_owned(),
                    |name| name.to_string_lossy().into_owned(),
                ),
                config_json: serde_json::json!({ "root": text }).to_string(),
                credential: None,
            })?,
        };
        let read = self.read_folder(&id, root);
        if read.is_err() && is_new {
            // A folder that never could be read should not stay in the list.
            let _ = self.remove_source(&id);
        }
        read
    }

    fn read_folder(&self, id: &SourceId, root: &Path) -> Result<FolderScan, RoveError> {
        let scan = rove_local::scan(id, root).map_err(|error| RoveError::Storage {
            kind: StorageErrorKind::Io,
            // Only the kind, because the message may name a folder.
            detail: error.kind().to_string(),
        })?;
        let tracks = scan
            .items
            .iter()
            .filter(|item| matches!(item, rove_types::Item::Track(_)))
            .count();
        self.replace_items(id, scan.items)?;
        tracing::info!(source = %id, tracks, unreadable = scan.unreadable, "folder read");
        Ok(FolderScan {
            tracks,
            unreadable: scan.unreadable,
        })
    }
}
