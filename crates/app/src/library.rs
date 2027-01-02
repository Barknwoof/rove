//! Changing the catalogue, and telling the client that it changed.

use rove_db::repo::revision;
use rove_db::{DbError, WriteTx};
use rove_library::sync;
use rove_types::{Item, RoveError, SourceId};

use crate::events::{Event, LibraryChange};
use crate::session::Rove;

impl Rove {
    /// Stores items as `source` described them, all or none.
    ///
    /// Give artists before albums and albums before tracks. This only adds and updates. The items
    /// are not matched with those of other sources by title, which `rove-library` does not do yet.
    pub fn store_items(&self, source: &SourceId, items: Vec<Item>) -> Result<(), RoveError> {
        let source = source.clone();
        self.write_library(move |tx| sync::add(tx, &source, &items))
    }

    /// Makes the catalogue of `source` exactly these items, all or none: what is not among them is removed.
    pub(crate) fn replace_items(
        &self,
        source: &SourceId,
        items: Vec<Item>,
    ) -> Result<(), RoveError> {
        let source = source.clone();
        let now = self.now_ms();
        self.write_library(move |tx| sync::replace(tx, &source, &items, now))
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
