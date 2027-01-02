//! The playlists of the servers.

use std::future::Future;
use std::sync::Arc;

use rove_db::repo::playlists as stored;
use rove_library::playlists;
use rove_library::sync::Wanted;
use rove_provider::{ErrorKind, Provider};
use rove_types::{ItemKey, Playlist, RoveError, SourceId, Track};
use tokio::task::JoinSet;

use crate::internal;
use crate::session::Rove;

/// How many are read at once. The music needs the connection as well.
const AT_ONCE: usize = 3;

type Answer = (Playlist, Result<Vec<Track>, rove_provider::ProviderError>);

async fn read(provider: Arc<dyn Provider>, playlist: Playlist) -> Answer {
    let tracks = match provider.features().playlists {
        Some(playlists) => playlists.tracks(&playlist.key).await,
        None => Err(ErrorKind::Unsupported.into()),
    };
    (playlist, tracks)
}

impl Rove {
    /// Reads the playlists that changed, and says how many. None if the source has no playlists.
    pub(crate) async fn read_playlists(
        self: &Arc<Self>,
        id: &SourceId,
        provider: &Arc<dyn Provider>,
        wanted: Wanted,
    ) -> Result<usize, RoveError> {
        let Some(feature) = provider.features().playlists else {
            return Ok(0);
        };
        let changed = self.turns.playlists_of(id);
        changed.lock().await.clear();
        let mut all = match feature.list().await {
            Ok(all) => all,
            // Some servers, and some accounts, have none.
            Err(error)
                if matches!(
                    error.kind,
                    ErrorKind::Unsupported | ErrorKind::NotPermitted | ErrorKind::NotFound
                ) =>
            {
                return Ok(0);
            }
            Err(error) => return Err(error.for_source(id.clone())),
        };
        let (source, listed) = (id.clone(), all.clone());
        let outdated = self
            .in_background(move |rove| {
                Ok((rove.db).read(|conn| playlists::outdated(conn, &source, &listed, wanted))?)
            })
            .await?;
        let mut waiting = outdated.into_iter();
        let mut running = JoinSet::new();
        for playlist in waiting.by_ref().take(AT_ONCE) {
            running.spawn(read(Arc::clone(provider), playlist));
        }
        let mut count = 0;
        while let Some(answer) = running.join_next().await {
            let (playlist, tracks) =
                answer.map_err(|_| internal("reading a playlist ended early"))?;
            match tracks {
                Ok(tracks) => {
                    let changed = changed.lock().await;
                    // What the change stored is newer.
                    if !changed.contains(&playlist.key) {
                        self.store_playlist(playlist, tracks).await?;
                        count += 1;
                    }
                }
                // It was deleted a moment ago.
                Err(error) if error.kind == ErrorKind::NotFound => {
                    all.retain(|other| other.key != playlist.key);
                }
                // For example too long. It stays as it was and is asked for again the next time.
                Err(error) if error.kind == ErrorKind::BadResponse => {
                    tracing::warn!(source = %id, %error, "a playlist could not be read");
                    changed.lock().await.insert(playlist.key);
                }
                Err(error) => return Err(error.for_source(id.clone())),
            }
            if let Some(playlist) = waiting.next() {
                running.spawn(read(Arc::clone(provider), playlist));
            }
        }
        let source = id.clone();
        let changed = changed.lock_owned().await;
        self.in_background(move |rove| {
            rove.write_library(move |tx| playlists::finish(tx, &source, &all, &changed))
        })
        .await?;
        Ok(count)
    }

    async fn store_playlist(
        self: &Arc<Self>,
        playlist: Playlist,
        tracks: Vec<Track>,
    ) -> Result<(), RoveError> {
        self.in_background(move |rove| {
            rove.write_library(move |tx| {
                playlists::store(tx, &playlist.key.source, &playlist, &tracks)
            })
        })
        .await
    }

    /// Asks the server for the tracks of one playlist again. Use it when the user opens one: a smart playlist changes
    /// without a sign of it in the list. What is stored can be shown meanwhile. Does not block.
    pub fn refresh_playlist(
        self: &Arc<Self>,
        id: i64,
    ) -> impl Future<Output = Result<(), RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_operation(self.new_operation(), move |_| async move {
            let missing = RoveError::NotFound { what: "playlist" };
            let key: ItemKey = rove
                .in_background(move |rove| {
                    let found = rove.db.read(|conn| stored::get(conn, id))?;
                    Ok(found.ok_or(missing)?.key)
                })
                .await?;
            let source = key.source.clone();
            let provider = rove.provider_of(&source).await?;
            let Some(feature) = provider.features().playlists else {
                return Ok(());
            };
            let changed = rove.turns.playlists_of(&source);
            let _turn = changed.lock().await;
            let tracks = feature.tracks(&key).await;
            let tracks = tracks.map_err(|error| error.for_source(source))?;
            rove.in_background(move |rove| {
                if rove.db.read(|conn| playlists::holds(conn, id, &tracks))? {
                    return Ok(());
                }
                rove.write_library(move |tx| playlists::refill(tx, id, &tracks))
            })
            .await
        })
    }
}
