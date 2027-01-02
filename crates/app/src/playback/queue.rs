//! The play queue: reading and changing it, filling it from the library, and keeping it between runs.

use std::collections::HashMap;
use std::sync::Arc;

use rove_audio::EntryId;
use rove_db::repo::browse::{self, Page};
use rove_db::repo::playlists;
use rove_db::repo::queue::{self as stored, Place, QueueEntry};
use rove_engine::Command;
use rove_types::{ArtworkRef, ItemKey, ItemKind, RoveError, SourceId};

use super::{PlayFrom, PlayItem, Playback, State};
use crate::lock;
use crate::session::Rove;
use crate::streaming::Origin;
use crate::views::MAX_PAGE;

/// Part of the queue, in the order it plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuePage {
    /// Another number whenever the queue has other entries or another order.
    pub revision: u64,
    pub total: u32,
    /// Where in the whole queue the current entry is. None when nothing is played or held.
    pub current: Option<u32>,
    pub offset: u32,
    pub rows: Vec<QueueRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueRow {
    /// Names this entry as long as the program runs. The same track can be in the queue twice.
    pub entry: u64,
    pub key: ItemKey,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub artwork: Option<ArtworkRef>,
    pub duration_ms: u64,
}

/// The queue as it is in the database.
#[derive(Default)]
pub(super) struct Stored {
    items: Vec<Arc<PlayItem>>,
    place: Option<Place>,
    /// The newest revision of the player's queue that was compared with it.
    seen: u64,
    /// Set from a request to play until the player has carried it out. What it says before is about the old queue.
    ahead: bool,
}

/// The stored queue, as far as its tracks are still in the library.
pub(super) struct Restored {
    items: Vec<Arc<PlayItem>>,
    start: usize,
    position_ms: u64,
    complete: bool,
}

fn same(a: &[Arc<PlayItem>], b: &[Arc<PlayItem>]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b))
}

impl Playback {
    /// Reads up to [`MAX_PAGE`] entries. Cheap, also for a long queue, and it does not wait for the database.
    pub fn queue(&self, offset: u32, limit: u32) -> QueuePage {
        let queue = self.engine.queue();
        let count = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
        let places = queue.order.iter().skip(offset as usize);
        let entries = places.filter_map(|at| queue.entries.get(*at as usize));
        let rows = entries.take(limit.min(MAX_PAGE) as usize).map(|entry| {
            let item = &entry.item;
            QueueRow {
                entry: entry.id,
                key: item.key(),
                title: item.title.clone(),
                artist: item.artist.clone(),
                album: item.album.clone(),
                artwork: item.artwork.clone(),
                duration_ms: item.duration_ms,
            }
        });
        let place = self.engine.place();
        QueuePage {
            revision: queue.revision,
            total: count(queue.order.len()),
            current: place.filter(|_| !lock(&self.state).ended).map(count),
            offset,
            rows: rows.collect(),
        }
    }

    /// Plays this entry of the queue from its start.
    pub fn jump_to(&self, entry: u64) {
        *lock(&self.state) = State::default();
        self.send(Command::Jump(entry));
    }

    /// Takes this entry out. If it is the one playing, the one after it plays.
    pub fn remove_from_queue(&self, entry: u64) {
        self.send(Command::Remove(entry));
    }

    /// Moves this entry to a place in the playing order. While shuffled, the new place is not kept for the next run.
    pub fn move_in_queue(&self, entry: u64, to: u32) {
        let to = to as usize;
        self.send(Command::Move { entry, to });
    }

    /// Takes out everything after the current entry.
    pub fn clear_upcoming(&self) {
        self.send(Command::ClearUpcoming);
    }

    /// Puts these tracks right after the current one, or plays them if there is none. It reads the library, so it
    /// blocks for a moment. The row in `from` counts only when they are played.
    pub fn play_next(&self, from: PlayFrom) -> Result<(), RoveError> {
        self.add(from, Command::AddNext)
    }

    /// The same, at the end of the queue.
    pub fn play_last(&self, from: PlayFrom) -> Result<(), RoveError> {
        self.add(from, Command::AddLast)
    }

    fn add(
        &self,
        from: PlayFrom,
        command: fn(Vec<Arc<PlayItem>>) -> Command<Arc<PlayItem>>,
    ) -> Result<(), RoveError> {
        if self.engine.queue().entries.is_empty() || lock(&self.state).ended {
            return self.play(from);
        }
        let (items, _) = self.rove.queue_of(from)?;
        if items.is_empty() {
            return Err(RoveError::NotFound {
                what: "music to play",
            });
        }
        self.send(command(items));
        Ok(())
    }

    /// Where to go on once playback has ended: where it was stopped, or at the start after the last entry.
    pub(super) fn start_again(&self) -> Option<EntryId> {
        let queue = self.engine.queue();
        let place = self.engine.place()?;
        let place = if place + 1 < queue.order.len() {
            place
        } else {
            0
        };
        let at = *queue.order.get(place)? as usize;
        Some(queue.entries.get(at)?.id)
    }

    /// Stores a new queue that the player has been asked for. `seen` is the revision of its queue before that.
    pub(super) fn store_queue(
        &self,
        items: Vec<Arc<PlayItem>>,
        start: usize,
        seen: u64,
    ) -> Result<(), RoveError> {
        let place = Place {
            index: start,
            position_ms: 0,
        };
        let mut stored = lock(&self.stored);
        self.write_queue(&items, place)?;
        *stored = Stored {
            items,
            place: Some(place),
            seen,
            ahead: true,
        };
        Ok(())
    }

    pub(super) fn load(&self, restored: Restored) {
        let Restored {
            items,
            start,
            position_ms,
            complete,
        } = restored;
        let seen = self.engine.queue().revision;
        self.send(Command::Load {
            items: items.clone(),
            start,
            position_ms,
        });
        *lock(&self.stored) = Stored {
            // What is gone is taken out of the database too, the next time something is stored.
            items: if complete { items } else { Vec::new() },
            place: None,
            seen,
            ahead: true,
        };
    }

    /// Stores what has changed of the queue and of the place in it.
    pub(super) fn save_queue(&self) -> Result<(), RoveError> {
        let mut stored = lock(&self.stored);
        let queue = self.engine.queue();
        if stored.ahead && queue.revision == stored.seen {
            return Ok(());
        }
        let Some(index) = self.engine.place().and_then(|at| queue.order.get(at)) else {
            return Ok(());
        };
        let place = Place {
            index: *index as usize,
            position_ms: self.engine.position_ms(),
        };
        if queue.revision != stored.seen {
            let items: Vec<_> = (queue.entries.iter())
                .map(|entry| Arc::clone(&entry.item))
                .collect();
            if !same(&items, &stored.items) {
                self.write_queue(&items, place)?;
                stored.items = items;
                stored.place = Some(place);
            }
            stored.seen = queue.revision;
            stored.ahead = false;
        }
        if stored.place != Some(place) && self.engine.current().is_some() {
            let now = self.rove.now_ms();
            (self.rove.db).write(move |tx| stored::save_place(tx, place, now))?;
            stored.place = Some(place);
        }
        Ok(())
    }

    fn write_queue(&self, items: &[Arc<PlayItem>], place: Place) -> Result<(), RoveError> {
        let entries: Vec<QueueEntry> = items.iter().map(|item| item.stored()).collect();
        let now = self.rove.now_ms();
        (self.rove.db).write(move |tx| stored::save(tx, &entries, place, now))?;
        Ok(())
    }
}

impl Rove {
    /// How the tracks of each source are reached.
    fn origins(&self) -> Result<HashMap<SourceId, Origin>, RoveError> {
        let sources = self.sources()?.into_iter();
        Ok(sources
            .filter_map(|source| Some((source.id.clone(), Origin::of(&source)?)))
            .collect())
    }

    /// The stored queue, as far as its tracks are still in the library, with where to be in it.
    pub(super) fn stored_queue(&self) -> Result<Option<Restored>, RoveError> {
        let origins = self.origins()?;
        let Some((entries, place)) = self.db.read(stored::load)? else {
            return Ok(None);
        };
        // A source id that no longer parses belongs to nothing that could be played.
        let ids: HashMap<&str, &SourceId> = origins.keys().map(|id| (id.as_str(), id)).collect();
        let tracks = self.db.read(|conn| {
            let mut tracks = Vec::new();
            for (at, entry) in entries.iter().enumerate() {
                let Some(source) = ids.get(entry.source.as_str()) else {
                    continue;
                };
                let id = entry.remote_id.as_str();
                let key = ItemKey::new((*source).clone(), ItemKind::Track, id);
                if let Some(track) = browse::track_by_key(conn, &key)? {
                    tracks.push((at, track, entry.context.as_deref().map(Arc::from)));
                }
            }
            Ok(tracks)
        })?;
        let mut items = Vec::new();
        let (mut start, mut position_ms) = (0, 0);
        for (at, track, context) in tracks {
            let Some(origin) = origins.get(&track.key.source) else {
                continue;
            };
            if at < place.index {
                start += 1;
            }
            // If the track that was playing is gone, the one after it starts from its beginning.
            if at == place.index {
                position_ms = place.position_ms;
            }
            items.push(Arc::new(PlayItem::new(origin, track, context)));
        }
        if items.is_empty() {
            return Ok(None);
        }
        Ok(Some(Restored {
            start: start.min(items.len() - 1),
            complete: items.len() == entries.len(),
            items,
            position_ms,
        }))
    }

    /// The tracks of `from` that can be played, and where among them to start.
    pub(super) fn queue_of(
        &self,
        from: PlayFrom,
    ) -> Result<(Vec<Arc<PlayItem>>, usize), RoveError> {
        let origins = self.origins()?;
        let context: Arc<str> = from.context().into();
        let (rows, row) = self.db.read(|conn| {
            Ok(match from {
                PlayFrom::Album { id, row } => (browse::album_tracks(conn, id)?, row as usize),
                PlayFrom::Playlist { id, row } => (playlists::all_tracks(conn, id)?, row as usize),
                PlayFrom::Found { tracks, row } => {
                    let (mut found, mut start) = (Vec::new(), 0);
                    for (at, id) in tracks.into_iter().enumerate() {
                        if at == row as usize {
                            start = found.len();
                        }
                        // One can have gone since the search.
                        found.extend(browse::track(conn, id)?);
                    }
                    (found, start)
                }
                PlayFrom::Albums { order, row } => {
                    let page = Page {
                        offset: row,
                        limit: 1,
                    };
                    let tracks = match browse::albums(conn, order, page)?.rows.first() {
                        Some(album) => browse::album_tracks(conn, album.id)?,
                        None => Vec::new(),
                    };
                    (tracks, 0)
                }
                PlayFrom::Songs { order, row } => (browse::all_tracks(conn, order)?, row as usize),
            })
        })?;
        let mut items = Vec::new();
        let mut start = 0;
        for (at, track) in rows.into_iter().enumerate() {
            let Some(origin) = origins.get(&track.key.source) else {
                continue;
            };
            if at < row {
                start += 1;
            }
            items.push(Arc::new(PlayItem::new(
                origin,
                track,
                Some(Arc::clone(&context)),
            )));
        }
        let start = start.min(items.len().saturating_sub(1));
        Ok((items, start))
    }
}
