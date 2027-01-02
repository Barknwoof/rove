//! Copying what a source reports into the database.
//!
//! A run is a series of batches. Each batch is stored in one write together with the place to continue from, so a run
//! that is cut off goes on where it was. The caller asks the provider and owns the transaction.

use rove_db::repo::{catalogue, sync_state};
use rove_db::rusqlite::Connection;
use rove_db::{DbError, WriteTx};
use rove_provider::{ChangeBatch, Cursor, ScanKind};
use rove_types::{Item, ItemKind, Redacted, SourceId};

use crate::pending;

/// The sync scope of a source's tracks, albums and artists.
pub const CATALOGUE: &str = "catalogue";

/// How many items to ask for at once.
pub const BATCH: u32 = 500;

/// How many items a run brought.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Synced {
    pub tracks: usize,
    pub albums: usize,
    pub artists: usize,
    pub playlists: usize,
}

impl Synced {
    pub fn add(&mut self, items: &[Item]) {
        for item in items {
            match item {
                Item::Track(_) => self.tracks += 1,
                Item::Album(_) => self.albums += 1,
                Item::Artist(_) => self.artists += 1,
            }
        }
    }
}

/// What a run is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// What changed since the last run, as far as the source can tell.
    News,
    /// The whole library.
    Everything,
}

/// Where the next batch continues: in a run that was cut off, or after the last complete one. `None` reads everything.
pub fn place(
    conn: &Connection,
    source: &SourceId,
    wanted: Wanted,
) -> Result<Option<Cursor>, DbError> {
    let state = sync_state::get(conn, source, CATALOGUE)?;
    let state = state.filter(|state| wanted == Wanted::News || state.finished_ms.is_none());
    Ok(state.and_then(|state| state.cursor).map(Cursor))
}

/// Stores a batch and where it ends. The last batch of a full scan also removes what the scan did not mention.
pub fn store(
    tx: &WriteTx<'_>,
    source: &SourceId,
    batch: &ChangeBatch,
    now_ms: i64,
) -> Result<(), DbError> {
    let state = sync_state::get(tx, source, CATALOGUE)?;
    // A full scan that is under way keeps its generation, also if the provider had to begin it again: then the
    // items are only seen twice.
    let under_way = state.filter(|state| match batch.scan {
        ScanKind::Full => state.finished_ms.is_none(),
        ScanKind::Incremental => true,
    });
    let generation = match under_way {
        Some(state) => state.generation,
        None => sync_state::start_full(tx, source, CATALOGUE)?,
    };
    catalogue::batch(tx, source, generation, |rows| {
        write_items(rows, &batch.items)?;
        for key in &batch.removed {
            rows.remove(key)?;
        }
        if batch.scan == ScanKind::Full && !batch.more {
            remove_unseen(rows)?;
        }
        Ok(())
    })?;
    pending::keep(tx, source)?;
    sync_state::save_cursor(tx, source, CATALOGUE, &batch.next.0)?;
    if !batch.more {
        sync_state::finish(tx, source, CATALOGUE, now_ms)?;
    }
    Ok(())
}

/// Makes the catalogue of `source` exactly these items. It is for files, which say nothing about favourites and ratings,
/// so those stay. What is stored of `unread`, the paths of files and folders that could not be read, stays too.
pub fn replace(
    tx: &WriteTx<'_>,
    source: &SourceId,
    items: &[Item],
    unread: &[String],
    now_ms: i64,
) -> Result<(), DbError> {
    let generation = sync_state::start_full(tx, source, CATALOGUE)?;
    catalogue::batch(tx, source, generation, |rows| {
        rows.keep_marks();
        write_items(rows, items)?;
        rows.keep_unread(unread)?;
        remove_unseen(rows)
    })?;
    sync_state::finish(tx, source, CATALOGUE, now_ms)
}

/// Adds and updates items outside of a run.
pub fn add(tx: &WriteTx<'_>, source: &SourceId, items: &[Item]) -> Result<(), DbError> {
    let state = sync_state::get(tx, source, CATALOGUE)?;
    let generation = state.map_or(0, |state| state.generation);
    catalogue::batch(tx, source, generation, |rows| write_items(rows, items))
}

/// Notes why a run stopped. The next one continues from the same place.
pub fn fail(tx: &WriteTx<'_>, source: &SourceId, why: &Redacted) -> Result<(), DbError> {
    // Nothing is noted for a run that stopped before its first batch.
    if sync_state::get(tx, source, CATALOGUE)?.is_some() {
        sync_state::fail(tx, source, CATALOGUE, why)?;
    }
    Ok(())
}

fn write_items(rows: &mut catalogue::Batch<'_>, items: &[Item]) -> Result<(), DbError> {
    for item in items {
        match item {
            Item::Artist(artist) => rows.artist(artist, "")?,
            Item::Album(album) => rows.album(album, "")?,
            Item::Track(track) => rows.track(track, "")?,
        };
    }
    Ok(())
}

fn remove_unseen(rows: &mut catalogue::Batch<'_>) -> Result<(), DbError> {
    rows.remove_stale(ItemKind::Track)?;
    rows.remove_stale(ItemKind::Album)?;
    rows.remove_stale(ItemKind::Artist)?;
    Ok(())
}
