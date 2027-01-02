//! Change runs, single items and images.

use std::collections::HashSet;

use rove_provider::{ChangeBatch, Cursor, ErrorKind, ScanKind};
use rove_types::{ArtworkRef, Item, ItemKey, ItemKind};

use super::{Found, Suite};

const CHANGES: &str = "changes";
const ITEM: &str = "item";
const ARTWORK: &str = "artwork";

/// The keys that must have come before this item, if the run has them at all.
fn references(item: &Item) -> Vec<&ItemKey> {
    let (credits, album) = match item {
        Item::Track(track) => (track.credits.as_slice(), track.album.as_ref()),
        Item::Album(album) => (album.credits.as_slice(), None),
        Item::Artist(_) => return Vec::new(),
    };
    let artists = credits.iter().filter_map(|credit| credit.key.as_ref());
    artists.chain(album.map(|album| &album.key)).collect()
}

fn artwork_of(item: &Item) -> Option<&ArtworkRef> {
    match item {
        Item::Album(album) => album.artwork.as_ref(),
        Item::Artist(artist) => artist.artwork.as_ref(),
        Item::Track(_) => None,
    }
}

impl Suite<'_> {
    pub(super) async fn catalogue(&mut self) -> Found {
        let (items, end) = self.run(None, true).await;
        if let Some(end) = end {
            // Nothing or little changed since. Which kind of run this is depends on the server.
            self.run(Some(end), false).await;
        }
        let unknown = Cursor("rove-testkit: not a cursor".to_owned());
        self.run(Some(unknown), true).await;

        let found = Found { items };
        self.items(&found).await;
        self.artwork(&found).await;
        found
    }

    /// Reads one run to its end and gives its items and last cursor.
    async fn run(&mut self, after: Option<Cursor>, full: bool) -> (Vec<Item>, Option<Cursor>) {
        let mut items: Vec<Item> = Vec::new();
        let mut cursor = after;
        let mut scan = None;
        for _ in 0..self.options.max_batches {
            let call = self.provider.catalogue();
            let answer = call.changes(cursor.clone(), self.options.batch).await;
            let Some(batch) = self.succeeded(CHANGES, "changes", answer) else {
                return (items, None);
            };
            let kind = *scan.get_or_insert(batch.scan);
            let missed = kind == ScanKind::Full && !batch.more;
            self.require(
                batch.scan == kind || missed,
                CHANGES,
                "the kind changed within a run",
            );
            self.batch(&batch);
            if batch.more && Some(&batch.next) == cursor.as_ref() {
                self.broken(
                    CHANGES,
                    "a run stands still: the next cursor is the old one",
                );
                return (items, None);
            }
            items.extend(batch.items);
            cursor = Some(batch.next);
            if !batch.more {
                if full {
                    let is_full = scan == Some(ScanKind::Full);
                    self.require(is_full, CHANGES, "a run without a known cursor is not full");
                }
                self.order(&items);
                return (items, cursor);
            }
        }
        self.broken(CHANGES, "a run does not end");
        (items, None)
    }

    fn batch(&mut self, batch: &ChangeBatch) {
        let ours = |key: &ItemKey| key.source == self.source;
        let keys = batch.items.iter().map(Item::key);
        let foreign = !keys.chain(&batch.removed).all(ours);
        self.require(!foreign, CHANGES, "an item belongs to another source");
        let kinds_fit = batch.items.iter().all(|item| {
            let kind = match item {
                Item::Track(_) => ItemKind::Track,
                Item::Album(_) => ItemKind::Album,
                Item::Artist(_) => ItemKind::Artist,
            };
            item.key().kind == kind
        });
        self.require(kinds_fit, CHANGES, "a key has the wrong kind");
        let removes = batch.scan == ScanKind::Full && !batch.removed.is_empty();
        self.require(!removes, CHANGES, "a full scan lists removed items");
    }

    fn order(&mut self, items: &[Item]) {
        let all: HashSet<_> = items.iter().map(Item::key).collect();
        let mut seen = HashSet::new();
        for item in items {
            for key in references(item) {
                if all.contains(key) && !seen.contains(key) {
                    self.broken(CHANGES, "an item comes before one that it refers to");
                    return;
                }
            }
            seen.insert(item.key());
        }
    }

    async fn items(&mut self, found: &Found) {
        let catalogue = self.provider.catalogue();
        for kind in [ItemKind::Artist, ItemKind::Album, ItemKind::Track] {
            let Some(key) = found.first(kind) else {
                self.skip(ITEM, format!("the library has no {kind}"));
                continue;
            };
            let answer = catalogue.item(key).await;
            if let Some(item) = self.succeeded(ITEM, "a known item", answer) {
                self.require(item.key() == key, ITEM, "the answer is another item");
            }
            let foreign = self.foreign(key);
            let answer = catalogue.item(&foreign).await;
            self.failed(
                ITEM,
                "an item of another source",
                ErrorKind::NotFound,
                answer,
            );
            let answer = catalogue.item(&self.missing(kind)).await;
            self.failed(ITEM, "a missing item", ErrorKind::NotFound, answer);
        }
        for kind in [ItemKind::Playlist, ItemKind::Genre] {
            let answer = catalogue.item(&self.missing(kind)).await;
            let expected = ErrorKind::Unsupported;
            self.failed(ITEM, "a playlist or genre", expected, answer);
        }
    }

    async fn artwork(&mut self, found: &Found) {
        let Some(artwork) = found.items.iter().find_map(artwork_of) else {
            return self.skip(ARTWORK, "no item has an image");
        };
        for size in [None, Some(64)] {
            let answer = self.provider.catalogue().artwork(artwork, size).await;
            if let Some(mut body) = self.succeeded(ARTWORK, "a known image", answer) {
                let bytes = self.read_all(ARTWORK, body.as_mut()).await;
                self.require(
                    bytes.is_none_or(|bytes| !bytes.is_empty()),
                    ARTWORK,
                    "an image is empty",
                );
            }
        }
    }
}
