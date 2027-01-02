//! Changing the playlists of a server.
//!
//! The server is told first, and then what it has now is stored. So a playlist cannot be changed while the server is
//! away, and the one here never differs from the one there because of Rove.

use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;

use rove_db::repo::playlists::{self as stored, PlaylistRow};
use rove_db::repo::sources;
use rove_library::playlists;
use rove_provider::{PlaylistEdit, Playlists, Provider, ProviderError};
use rove_types::{ErrorKind, ItemKey, RoveError, SourceId, Track};
use tokio::sync::OwnedMutexGuard;

use crate::session::Rove;

const GONE: RoveError = RoveError::NotFound { what: "playlist" };

fn feature(provider: &Arc<dyn Provider>) -> Result<&dyn Playlists, ProviderError> {
    let found = provider.features().playlists;
    found.ok_or_else(|| ErrorKind::Unsupported.into())
}

fn name_of(name: &str) -> Result<String, RoveError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(RoveError::InvalidInput {
            what: "playlist name",
        });
    }
    Ok(name.to_owned())
}

impl Rove {
    /// The playlists that a track of this source can be added to, by name. `None` if the source has no playlists, like
    /// a folder.
    pub fn playlists_for(&self, source: &SourceId) -> Result<Option<Vec<PlaylistRow>>, RoveError> {
        let found = self.db.read(|conn| {
            let source = sources::get(conn, source)?;
            let source = source.filter(|source| source.kind == rove_subsonic::KIND);
            source
                .map(|source| stored::editable(conn, &source.id))
                .transpose()
        })?;
        Ok(found)
    }

    /// Makes a playlist on a server, and gives its id here. All tracks must be of that server.
    pub fn create_playlist(
        self: &Arc<Self>,
        source: SourceId,
        name: String,
        tracks: Vec<ItemKey>,
    ) -> impl Future<Output = Result<i64, RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_operation(self.new_operation(), move |_| async move {
            let name = name_of(&name)?;
            let provider = rove.provider_of(&source).await?;
            let failed = |error: ProviderError| error.for_source(source.clone());
            let feature = feature(&provider).map_err(failed)?;
            let mut changed = rove.turns.playlists_of(&source).lock_owned().await;
            let mut playlist = feature.create(&name, &tracks).await.map_err(failed)?;
            changed.insert(playlist.key.clone());
            // It is there now, so a failure from here on must not look as if it were not.
            let tracks = feature.tracks(&playlist.key).await.unwrap_or_else(|error| {
                tracing::warn!(%error, "a new playlist was not read");
                // The next sync sees another time, and reads it.
                playlist.updated_ms = None;
                Vec::new()
            });
            rove.in_background(move |rove| {
                let id = rove.write_library(move |tx| {
                    playlists::store(tx, &playlist.key.source, &playlist, &tracks)?;
                    stored::id_of(tx, &playlist.key)
                })?;
                id.ok_or(GONE)
            })
            .await
        })
    }

    /// Adds tracks of the same server at the end.
    pub fn add_to_playlist(
        self: &Arc<Self>,
        id: i64,
        tracks: Vec<ItemKey>,
    ) -> impl Future<Output = Result<(), RoveError>> + Send + 'static {
        let edit = PlaylistEdit {
            append: tracks,
            ..PlaylistEdit::default()
        };
        self.edit_playlist(id, move |_| Ok(edit))
    }

    /// Takes one track out. `row` is where the user saw it. If the playlist was changed elsewhere meanwhile, it is
    /// looked for, and nothing is taken out if it is not clear which one was meant.
    pub fn take_from_playlist(
        self: &Arc<Self>,
        id: i64,
        row: u32,
        track: ItemKey,
    ) -> impl Future<Output = Result<(), RoveError>> + Send + 'static {
        self.edit_playlist(id, move |now| {
            let place = place_of(now, row, &track).ok_or(RoveError::NotFound { what: "track" })?;
            Ok(PlaylistEdit {
                remove: vec![place],
                ..PlaylistEdit::default()
            })
        })
    }

    fn edit_playlist(
        self: &Arc<Self>,
        id: i64,
        edit: impl FnOnce(&[Track]) -> Result<PlaylistEdit, RoveError> + Send + 'static,
    ) -> impl Future<Output = Result<(), RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_operation(self.new_operation(), move |_| async move {
            let (key, provider) = rove.playlist_at(id).await?;
            let _turn = rove.turn_of(&key).await;
            let failed = |error: ProviderError| error.for_source(key.source.clone());
            let feature = feature(&provider).map_err(failed)?;
            let edit = edit(&feature.tracks(&key).await.map_err(failed)?)?;
            feature.edit(&key, edit).await.map_err(failed)?;
            match feature.tracks(&key).await {
                Ok(tracks) => {
                    rove.in_background(move |rove| {
                        rove.write_library(move |tx| playlists::refill(tx, id, &tracks))
                    })
                    .await
                }
                // It is done there. The next sync or opening it brings it here.
                Err(error) => {
                    tracing::warn!(%error, "a changed playlist was not read again");
                    Ok(())
                }
            }
        })
    }

    pub fn rename_playlist(
        self: &Arc<Self>,
        id: i64,
        name: String,
    ) -> impl Future<Output = Result<(), RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_operation(self.new_operation(), move |_| async move {
            let name = name_of(&name)?;
            let (key, provider) = rove.playlist_at(id).await?;
            let _turn = rove.turn_of(&key).await;
            let failed = |error: ProviderError| error.for_source(key.source.clone());
            let edit = PlaylistEdit {
                name: Some(name.clone()),
                ..PlaylistEdit::default()
            };
            let feature = feature(&provider).map_err(failed)?;
            feature.edit(&key, edit).await.map_err(failed)?;
            rove.in_background(move |rove| {
                rove.write_library(move |tx| stored::rename(tx, id, &name))
            })
            .await
        })
    }

    /// Deletes a playlist on its server too. It cannot be undone.
    pub fn delete_playlist(
        self: &Arc<Self>,
        id: i64,
    ) -> impl Future<Output = Result<(), RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_operation(self.new_operation(), move |_| async move {
            let (key, provider) = rove.playlist_at(id).await?;
            let _turn = rove.turn_of(&key).await;
            let failed = |error: ProviderError| error.for_source(key.source.clone());
            match feature(&provider).map_err(failed)?.delete(&key).await {
                // Someone else was faster.
                Err(error) if error.kind != ErrorKind::NotFound => return Err(failed(error)),
                Ok(()) | Err(_) => {}
            }
            rove.in_background(move |rove| rove.write_library(move |tx| stored::remove(tx, id)))
                .await
        })
    }

    /// Changes of playlists come one after the other. Hold it until the new state is stored here.
    async fn turn_of(&self, playlist: &ItemKey) -> OwnedMutexGuard<HashSet<ItemKey>> {
        let changed = self.turns.playlists_of(&playlist.source);
        let mut changed = changed.lock_owned().await;
        changed.insert(playlist.clone());
        changed
    }

    async fn playlist_at(
        self: &Arc<Self>,
        id: i64,
    ) -> Result<(ItemKey, Arc<dyn Provider>), RoveError> {
        let key = self
            .in_background(move |rove| {
                let found = rove.db.read(|conn| stored::get(conn, id))?;
                Ok(found.ok_or(GONE)?.key)
            })
            .await?;
        let provider = self.provider_of(&key.source).await?;
        Ok((key, provider))
    }
}

fn place_of(now: &[Track], row: u32, track: &ItemKey) -> Option<u32> {
    if now
        .get(row as usize)
        .is_some_and(|there| there.key == *track)
    {
        return Some(row);
    }
    let mut places = (0..).zip(now).filter(|(_, there)| there.key == *track);
    let (place, _) = places.next()?;
    places.next().is_none().then_some(place)
}
