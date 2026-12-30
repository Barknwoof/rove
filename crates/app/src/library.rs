//! Changing the catalogue, and telling the client that it changed.

use rove_db::repo::{catalogue, revision, sync_state};
use rove_db::{DbError, WriteTx};
use rove_types::{Item, ItemKind, RoveError, SourceId};

use crate::events::{Event, LibraryChange};
use crate::session::Rove;

/// The sync scope of a source's tracks, albums and artists.
const CATALOGUE: &str = "catalogue";

impl Rove {
    /// Stores items as `source` described them, all or none.
    ///
    /// Give artists before albums and albums before tracks. This only adds and updates. The items
    /// are not matched with those of other sources by title, which is the job of `rove-library`.
    pub fn store_items(&self, source: &SourceId, items: Vec<Item>) -> Result<(), RoveError> {
        let source = source.clone();
        self.write_library(move |tx| {
            let state = sync_state::get(tx, &source, CATALOGUE)?;
            let generation = state.map_or(0, |state| state.generation);
            catalogue::batch(tx, &source, generation, |batch| {
                for item in &items {
                    match item {
                        Item::Artist(artist) => batch.artist(artist, "")?,
                        Item::Album(album) => batch.album(album, "")?,
                        Item::Track(track) => batch.track(track, "")?,
                    };
                }
                Ok(())
            })
        })
    }

    /// Makes the catalogue of `source` exactly these items, all or none: what is not among them is removed.
    pub(crate) fn replace_items(
        &self,
        source: &SourceId,
        items: Vec<Item>,
    ) -> Result<(), RoveError> {
        let source = source.clone();
        let now = self.now_ms();
        self.write_library(move |tx| {
            let generation = sync_state::start_full(tx, &source, CATALOGUE)?;
            catalogue::batch(tx, &source, generation, |batch| {
                for item in &items {
                    match item {
                        Item::Artist(artist) => batch.artist(artist, "")?,
                        Item::Album(album) => batch.album(album, "")?,
                        Item::Track(track) => batch.track(track, "")?,
                    };
                }
                batch.remove_stale(ItemKind::Track)?;
                batch.remove_stale(ItemKind::Album)?;
                batch.remove_stale(ItemKind::Artist)?;
                Ok(())
            })?;
            sync_state::finish(tx, &source, CATALOGUE, now)
        })
    }

    /// The time, as the database stores it.
    pub(crate) fn now_ms(&self) -> i64 {
        let since = self.clock.now().duration_since(std::time::UNIX_EPOCH);
        since.map_or(0, |time| {
            i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
        })
    }

    /// Every write that can move a list goes through here. After the commit it announces the kinds
    /// whose revision rose.
    pub(crate) fn write_library<T: Send + 'static>(
        &self,
        job: impl FnOnce(&WriteTx<'_>) -> Result<T, DbError> + Send + 'static,
    ) -> Result<T, RoveError> {
        let (result, change) = self.db.write(move |tx| {
            let before = revision::get(tx)?;
            let result = job(tx)?;
            let after = revision::get(tx)?;
            let change = LibraryChange {
                tracks: before.tracks != after.tracks,
                albums: before.albums != after.albums,
                artists: before.artists != after.artists,
            };
            Ok((result, change))
        })?;
        self.events.send(Event::Library(change));
        Ok(result)
    }
}
