//! Keeping the playlists of a source in step.
//!
//! The list of all playlists is one question, and the tracks of each are another. So only the tracks of those that
//! changed are asked for. Each playlist is stored when it arrives, and a run that is cut off goes on with the rest.

/// The last step of a run: `all` is what the source listed.
pub use rove_db::repo::playlists::finish;
use rove_db::repo::{browse, playlists};
use rove_db::rusqlite::Connection;
use rove_db::{DbError, WriteTx};
use rove_types::{Item, Playlist, SourceId, Track};

use crate::sync::{self, Wanted};

/// Those of `all` whose tracks have to be read.
pub fn outdated(
    conn: &Connection,
    source: &SourceId,
    all: &[Playlist],
    wanted: Wanted,
) -> Result<Vec<Playlist>, DbError> {
    let stored = playlists::stamps(conn, source)?;
    let same = |list: &Playlist| {
        let old = stored
            .iter()
            .find(|old| *old.remote_id == *list.key.remote_id);
        old.is_some_and(|old| {
            old.complete
                && list.updated_ms == Some(old.updated_ms)
                && list.track_count == old.remote_count
        })
    };
    let outdated = all
        .iter()
        .filter(|list| wanted == Wanted::Everything || !same(list));
    Ok(outdated.cloned().collect())
}

/// Stores one playlist. Tracks that the catalogue does not have yet are added to it.
pub fn store(
    tx: &WriteTx<'_>,
    source: &SourceId,
    playlist: &Playlist,
    tracks: &[Track],
) -> Result<(), DbError> {
    add_missing(tx, source, tracks)?;
    playlists::store(tx, source, playlist, tracks)
}

fn add_missing(tx: &WriteTx<'_>, source: &SourceId, tracks: &[Track]) -> Result<(), DbError> {
    let mut missing = Vec::new();
    for track in tracks {
        if browse::track_by_key(tx, &track.key)?.is_none() {
            missing.push(Item::Track(Box::new(track.clone())));
        }
    }
    if !missing.is_empty() {
        sync::add(tx, source, &missing)?;
    }
    Ok(())
}

/// Whether the stored playlist has exactly these tracks.
pub fn holds(conn: &Connection, id: i64, tracks: &[Track]) -> Result<bool, DbError> {
    let stored = playlists::all_tracks(conn, id)?;
    Ok((stored.iter().map(|row| &row.key)).eq(tracks.iter().map(|track| &track.key)))
}

/// Gives a stored playlist other tracks and keeps the rest. It does nothing if the playlist is gone.
pub fn refill(tx: &WriteTx<'_>, id: i64, tracks: &[Track]) -> Result<(), DbError> {
    if let Some(row) = playlists::get(tx, id)? {
        add_missing(tx, &row.key.source, tracks)?;
        playlists::set_tracks(tx, id, &row.key.source, tracks)?;
    }
    Ok(())
}
