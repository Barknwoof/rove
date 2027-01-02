//! Keeping the library in step with the folders while the program runs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use rove_types::{RoveError, SourceId};

use crate::folders::{LOCAL, root_of};
use crate::lock;
use crate::session::Rove;

/// The folders being watched. Watching goes on until this is dropped.
pub struct FolderWatch {
    rove: Arc<Rove>,
    watched: Mutex<HashMap<SourceId, rove_local::Watch>>,
}

impl FolderWatch {
    pub fn new(rove: Arc<Rove>) -> Self {
        Self {
            rove,
            watched: Mutex::default(),
        }
    }

    /// Stops watching everything, for example before the session closes.
    pub fn stop(&self) {
        lock(&self.watched).clear();
    }

    /// Watches every folder that was added, also one that was away since the last call. Call it after adding one. A
    /// folder that cannot be watched is still read at each start.
    pub fn refresh(&self) -> Result<(), RoveError> {
        let sources = self.rove.sources()?;
        let mut watched = lock(&self.watched);
        watched.retain(|id, _| sources.iter().any(|source| source.id == *id));
        for source in sources {
            if source.kind != LOCAL {
                continue;
            }
            if let Some(watch) = watched.get_mut(&source.id) {
                if let Err(error) = watch.renew() {
                    not_watched(&source.id, &error);
                }
                continue;
            }
            let Some(root) = root_of(&source.config_json) else {
                continue;
            };
            // Weak, so that a watch does not keep the session open.
            let rove = Arc::downgrade(&self.rove);
            let (id, folder) = (source.id.clone(), root.clone());
            let changed = move || {
                if let Some(rove) = rove.upgrade()
                    && let Err(error) = rove.read_folder(&id, &folder)
                {
                    tracing::warn!(source = %id, %error, "a changed folder could not be read");
                }
            };
            match rove_local::watch(&root, changed) {
                Ok(watch) => {
                    watched.insert(source.id, watch);
                }
                Err(error) => not_watched(&source.id, &error),
            }
        }
        Ok(())
    }
}

fn not_watched(source: &SourceId, error: &std::io::Error) {
    // Only the kind, because the message may name a folder.
    tracing::warn!(%source, kind = %error.kind(), "a folder cannot be watched");
}
