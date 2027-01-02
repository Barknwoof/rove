//! Changing playlists. The server is told first, so it has to be reachable.
//!
//! `id` is the `id` of a `PlaylistRow`, and tracks go by the `key` of a `TrackRow`.

use crate::core::{RoveCore, source};
use crate::error::CoreError;
use crate::media::item;
use crate::rows::{PlaylistRow, convert};

fn items(keys: Vec<String>) -> Result<Vec<rove_types::ItemKey>, CoreError> {
    keys.into_iter().map(item).collect()
}

#[uniffi::export]
impl RoveCore {
    /// The playlists that a track of this source can be added to, by name. Absent if the source has no playlists.
    pub async fn playlists_for(
        &self,
        source_id: String,
    ) -> Result<Option<Vec<PlaylistRow>>, CoreError> {
        let id = source(&source_id)?;
        let found = self.blocking(move |rove| rove.playlists_for(&id)).await?;
        Ok(found.map(convert))
    }

    /// Returns the id of the new playlist. All tracks must be of that source.
    pub async fn create_playlist(
        &self,
        source_id: String,
        name: String,
        tracks: Vec<String>,
    ) -> Result<i64, CoreError> {
        let (id, tracks) = (source(&source_id)?, items(tracks)?);
        Ok(self.rove.create_playlist(id, name, tracks).await?)
    }

    /// Adds tracks of the same source at the end.
    pub async fn add_to_playlist(&self, id: i64, tracks: Vec<String>) -> Result<(), CoreError> {
        Ok(self.rove.add_to_playlist(id, items(tracks)?).await?)
    }

    /// Takes one track out. `row` is where the user saw it. Fails with `NotFound` if the playlist was changed
    /// elsewhere and it is not clear which one was meant.
    pub async fn take_from_playlist(
        &self,
        id: i64,
        row: u32,
        track: String,
    ) -> Result<(), CoreError> {
        Ok(self.rove.take_from_playlist(id, row, item(track)?).await?)
    }

    pub async fn rename_playlist(&self, id: i64, name: String) -> Result<(), CoreError> {
        Ok(self.rove.rename_playlist(id, name).await?)
    }

    /// Deletes it on its server too. It cannot be undone.
    pub async fn delete_playlist(&self, id: i64) -> Result<(), CoreError> {
        Ok(self.rove.delete_playlist(id).await?)
    }

    /// Reads one playlist again. Call it when the user opens one, and show what is stored meanwhile: a smart playlist
    /// changes without a sign of it in the list.
    pub async fn refresh_playlist(&self, id: i64) -> Result<(), CoreError> {
        Ok(self.rove.refresh_playlist(id).await?)
    }
}
