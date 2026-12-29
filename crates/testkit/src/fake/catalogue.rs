//! The change feed, single items and images.

use std::collections::BTreeSet;
use std::sync::Arc;

use rove_provider::{ByteStream, Catalogue, ChangeBatch, Cursor, ErrorKind, Fut, ScanKind};
use rove_provider::{ProviderError, StreamInfo, StreamStart};
use rove_types::{Artist, ArtworkRef, Item, ItemKey, ItemKind, SourceId};

use super::playback::Body;
use super::{Call, FakeProvider, State, rank};

/// What one change run lists. It is fixed at the start, so that changes meanwhile leave no gap:
/// they come with the next run.
pub(super) struct Run {
    scan: ScanKind,
    items: Vec<Item>,
    removed: Vec<ItemKey>,
    /// The revision that the run brings its reader to.
    revision: usize,
}

/// What a cursor of the fake means.
enum Place {
    /// Everything up to this revision is known.
    After(usize),
    /// In the middle of a run.
    Within { run: u64, offset: usize },
}

impl State {
    fn read_cursor(&self, cursor: &Cursor) -> Option<Place> {
        let mut parts = cursor.0.split('.');
        let epoch: u64 = parts.next()?.parse().ok()?;
        let kind = parts.next()?;
        let first: u64 = parts.next()?.parse().ok()?;
        if epoch != self.epoch {
            return None;
        }
        match kind {
            "at" => {
                let revision = usize::try_from(first).ok()?;
                (revision <= self.changes.len()).then_some(Place::After(revision))
            }
            "run" => {
                let offset = parts.next()?.parse().ok()?;
                let known = self.runs.contains_key(&first);
                known.then_some(Place::Within { run: first, offset })
            }
            _ => None,
        }
    }

    fn start_run(&mut self, after: Option<usize>) -> u64 {
        let revision = self.changes.len();
        let run = match after {
            None => Run {
                scan: ScanKind::Full,
                items: self.items.values().cloned().collect(),
                removed: Vec::new(),
                revision,
            },
            Some(after) => {
                let changed: BTreeSet<_> = self.changes[after..]
                    .iter()
                    .map(|key| (rank(key.kind), key.clone()))
                    .collect();
                let (kept, gone): (Vec<_>, Vec<_>) = changed
                    .into_iter()
                    .partition(|key| self.items.contains_key(key));
                Run {
                    scan: ScanKind::Incremental,
                    items: kept.iter().map(|key| self.items[key].clone()).collect(),
                    removed: gone.into_iter().map(|(_, key)| key).collect(),
                    revision,
                }
            }
        };
        let id = self.runs.keys().max().map_or(1, |last| last + 1);
        self.runs.insert(id, run);
        id
    }

    fn batch(&mut self, after: Option<&Cursor>, limit: usize) -> ChangeBatch {
        let place = after.and_then(|cursor| self.read_cursor(cursor));
        let (id, offset) = match place {
            Some(Place::Within { run, offset }) => (run, offset),
            Some(Place::After(revision)) => (self.start_run(Some(revision)), 0),
            None => (self.start_run(None), 0),
        };
        let epoch = self.epoch;
        let run = &self.runs[&id];
        let start = offset.min(run.items.len());
        let end = start.saturating_add(limit.max(1)).min(run.items.len());
        let more = end < run.items.len();
        ChangeBatch {
            scan: run.scan,
            items: run.items[start..end].to_vec(),
            // With the last batch. Runs are kept, so that a batch can be read again.
            removed: if more {
                Vec::new()
            } else {
                run.removed.clone()
            },
            next: Cursor(if more {
                format!("{epoch}.run.{id}.{end}")
            } else {
                format!("{epoch}.at.{}", run.revision)
            }),
            more,
        }
    }
}

/// An endless run that always gives an item of another source.
fn garbage_batch() -> Result<ChangeBatch, ProviderError> {
    let other = SourceId::new("another-source").map_err(|_| ErrorKind::BadResponse)?;
    let key = ItemKey::new(other, ItemKind::Artist, "1");
    Ok(ChangeBatch {
        scan: ScanKind::Full,
        items: vec![Item::Artist(Box::new(Artist::new(key, "Nobody")))],
        removed: Vec::new(),
        next: Cursor("the same".to_owned()),
        more: true,
    })
}

impl Catalogue for FakeProvider {
    fn changes(&self, after: Option<Cursor>, limit: u32) -> Fut<'_, ChangeBatch> {
        self.answer(Call::Changes, move |garbage| {
            if garbage {
                return garbage_batch();
            }
            let limit = usize::try_from(limit).unwrap_or(usize::MAX);
            Ok(self.state().batch(after.as_ref(), limit))
        })
    }

    fn item<'a>(&'a self, key: &'a ItemKey) -> Fut<'a, Item> {
        self.answer(Call::Item, move |garbage| {
            let state = self.state();
            if garbage {
                let other = state.items.values().find(|item| item.key() != key);
                return other.cloned().ok_or(ErrorKind::BadResponse.into());
            }
            if key.source != self.descriptor.source {
                return Err(ErrorKind::NotFound.into());
            }
            if matches!(key.kind, ItemKind::Playlist | ItemKind::Genre) {
                return Err(ErrorKind::Unsupported.into());
            }
            state.item(key).cloned().ok_or(ErrorKind::NotFound.into())
        })
    }

    fn artwork<'a>(
        &'a self,
        artwork: &'a ArtworkRef,
        _max_px: Option<u32>,
    ) -> Fut<'a, Box<dyn ByteStream>> {
        self.answer(Call::Artwork, move |garbage| {
            let state = self.state();
            let found = state.library.artwork.get(&artwork.remote_id);
            let image = found
                .filter(|_| artwork.source == self.descriptor.source)
                .ok_or(ErrorKind::NotFound)?;
            let real = u64::try_from(image.len()).unwrap_or(u64::MAX);
            let info = StreamInfo {
                mime: Some("image/jpeg".to_owned()),
                total_bytes: Some(if garbage { real + 1_000 } else { real }),
                start: StreamStart::Byte(0),
                ranged: false,
                transcoded: false,
            };
            let body = Body::new(self, info, Arc::from(image.as_slice()));
            Ok(Box::new(body) as Box<dyn ByteStream>)
        })
    }
}
