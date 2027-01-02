//! Reading the whole library.
//!
//! The API has no list of changes, so a run is a full scan, or nothing if the server has not scanned its own folders
//! since the last one. See docs/PROJECT_STATUS.md.

use std::time::{SystemTime, UNIX_EPOCH};

use futures_util::{StreamExt, stream};
use rove_provider::{
    ByteStream, Catalogue, ChangeBatch, Cursor, ErrorKind, Fut, ProviderError, ScanKind,
};
use rove_types::{ArtworkRef, Item, ItemKey, ItemKind};

use crate::SubsonicProvider;
use crate::cursor::{Mark, Place, Step};
use crate::map;
use crate::stream::FileStream;
use crate::time::parse_ms;
use crate::wire;

/// The most that the API allows for a list of albums. Used for every page.
const MAX_PAGE: u32 = 500;
/// Albums that the walk asks for at the same time. `rove-net` allows four connections, and one of
/// them should stay free for the music.
const WALK_TOGETHER: usize = 3;
/// A server's scan says nothing about stars and ratings, or about play counts. So everything is read again after a day.
const TRUST_MARK_MS: i64 = 24 * 60 * 60 * 1000;
const MAX_ARTWORK_BYTES: u64 = 32 * 1024 * 1024;

/// One page: its items, and where the next one starts. Empty at the end of a step.
struct Page {
    items: Vec<Item>,
    /// With those that cannot be used, because they count for the offset.
    received: u32,
    first: String,
}

impl Page {
    fn new(items: Vec<Item>, received: usize, first: Option<&str>) -> Self {
        Self {
            items,
            received: u32::try_from(received).unwrap_or(u32::MAX),
            first: first.unwrap_or_default().to_owned(),
        }
    }
}

fn bad(detail: &str) -> ProviderError {
    ProviderError::new(ErrorKind::BadResponse, detail)
}

impl SubsonicProvider {
    async fn next_batch(
        &self,
        after: Option<Cursor>,
        limit: u32,
    ) -> Result<ChangeBatch, ProviderError> {
        let place = after.as_ref().and_then(Place::parse);
        let mut place = match place {
            Some(place) if place.step != Step::End => place,
            ended => {
                let first = match self.client.server().await?.open_subsonic {
                    true => Step::Artists,
                    false => Step::WalkArtists,
                };
                // Taken before the scan: what changes during it counts as new the next time.
                let mark = self.mark().await?;
                if let Some(ended) = ended.filter(|ended| is_current(ended, mark.as_ref())) {
                    return Ok(ChangeBatch {
                        scan: ScanKind::Incremental,
                        ..batch(Vec::new(), &ended)
                    });
                }
                Place::start_of(first, mark)
            }
        };
        loop {
            let page = match place.step {
                Step::End => {
                    // If the library changed meanwhile, pages may have moved and songs been passed over. Then nothing
                    // counts as gone, and the next run reads everything again.
                    let same = self.mark().await?.as_ref().map(Mark::library)
                        == place.mark.as_ref().map(Mark::library);
                    let scan = match same {
                        true => ScanKind::Full,
                        false => ScanKind::Incremental,
                    };
                    return Ok(ChangeBatch {
                        scan,
                        ..batch(Vec::new(), &place)
                    });
                }
                Step::WalkArtists => self.all_artists().await?,
                Step::WalkAlbums => self.walk_albums(place.offset, limit).await?,
                step => self.search_all(step, place.offset, limit).await?,
            };
            // Servers may give less than was asked for, so only an empty page is the end.
            if page.received == 0 {
                let next = match place.step {
                    Step::Artists => Step::Albums,
                    Step::Albums => Step::Songs,
                    // No songs at all: perhaps the server does not know the empty search after all.
                    // An empty library looks the same in the walk, only then it is certain.
                    Step::Songs if place.offset == 0 => Step::WalkArtists,
                    Step::WalkArtists => Step::WalkAlbums,
                    _ => Step::End,
                };
                place = Place::start_of(next, place.mark);
                continue;
            }
            if place.step == Step::WalkArtists {
                let next = Place::start_of(Step::WalkAlbums, place.mark);
                return Ok(batch(page.items, &next));
            }
            if !page.first.is_empty() && page.first == place.last_first {
                return Err(bad("the same page came twice"));
            }
            place.offset = place.offset.saturating_add(page.received);
            place.last_first = page.first;
            return Ok(batch(page.items, &place));
        }
    }

    /// `None` if the server does not tell when it scanned its folders, or is doing so now.
    async fn mark(&self) -> Result<Option<Mark>, ProviderError> {
        let status = match self.client.call("getScanStatus", &[]).await {
            Ok(reply) => reply.scan_status.unwrap_or_default(),
            // Old servers do not know the question, and some answer it only for the administrator.
            Err(error)
                if matches!(
                    error.kind,
                    ErrorKind::Unsupported
                        | ErrorKind::NotFound
                        | ErrorKind::NotPermitted
                        | ErrorKind::BadResponse
                        | ErrorKind::ServerFault
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let scanned_ms = status.last_scan.as_deref().and_then(parse_ms);
        Ok(match (status.scanning, scanned_ms, status.count) {
            (false, Some(scanned_ms), Some(count)) => Some(Mark {
                at_ms: now_ms(),
                scanned_ms,
                count,
            }),
            _ => None,
        })
    }

    /// OpenSubsonic servers must answer an empty search with everything.
    async fn search_all(&self, step: Step, offset: u32, limit: u32) -> Result<Page, ProviderError> {
        let (count, offset) = (limit.clamp(1, MAX_PAGE).to_string(), offset.to_string());
        let size = |wanted| if step == wanted { count.as_str() } else { "0" };
        let parameters = [
            ("query", ""),
            ("artistCount", size(Step::Artists)),
            ("artistOffset", &offset),
            ("albumCount", size(Step::Albums)),
            ("albumOffset", &offset),
            ("songCount", size(Step::Songs)),
            ("songOffset", &offset),
        ];
        let reply = self.client.call("search3", &parameters).await?;
        let found = reply.search_result3.unwrap_or_default();
        Ok(match step {
            Step::Artists => self.artists(found.artist),
            Step::Albums => {
                let (received, first) = (found.album.len(), found.album.first());
                let first = first.and_then(|album| album.id.clone());
                let albums = found.album.into_iter();
                let items = albums.filter_map(|album| self.album(album)).collect();
                Page::new(items, received, first.as_deref())
            }
            _ => {
                let (received, first) = (found.song.len(), found.song.first());
                let first = first.and_then(|song| song.id.clone());
                Page::new(self.songs(found.song), received, first.as_deref())
            }
        })
    }

    async fn all_artists(&self) -> Result<Page, ProviderError> {
        let reply = self.client.call("getArtists", &[]).await?;
        let index = reply.artists.unwrap_or_default().index;
        let artists = index.into_iter().flat_map(|index| index.artist).collect();
        Ok(self.artists(artists))
    }

    /// A page of albums, each with its tracks.
    async fn walk_albums(&self, offset: u32, limit: u32) -> Result<Page, ProviderError> {
        // `limit` counts tracks too, and an album has about ten.
        let (size, offset) = ((limit / 10).clamp(1, 50).to_string(), offset.to_string());
        let parameters = [
            ("type", "alphabeticalByName"),
            ("size", &*size),
            ("offset", &*offset),
        ];
        let reply = self.client.call("getAlbumList2", &parameters).await?;
        let albums = reply.album_list2.unwrap_or_default().album;
        let received = albums.len();
        let ids: Vec<_> = albums.into_iter().filter_map(|album| album.id).collect();
        let first = ids.first().cloned();
        let mut details = stream::iter(ids)
            .map(|id| async move { self.client.call("getAlbum", &[("id", &id)]).await })
            .buffered(WALK_TOGETHER);
        let mut items = Vec::new();
        while let Some(answer) = details.next().await {
            let mut album = match answer {
                Ok(reply) => reply.album.ok_or_else(|| bad("an album is missing"))?,
                // Removed since the page was made.
                Err(error) if error.kind == ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let songs = std::mem::take(&mut album.song);
            items.extend(self.album(album));
            items.extend(self.songs(songs));
        }
        Ok(Page::new(items, received, first.as_deref()))
    }

    fn artists(&self, artists: Vec<wire::Artist>) -> Page {
        let (received, first) = (artists.len(), artists.first());
        let first = first.and_then(|artist| artist.id.clone());
        let artists = artists.into_iter();
        let items = artists
            .filter_map(|artist| map::artist(self.source(), artist))
            .map(|artist| Item::Artist(Box::new(artist)))
            .collect();
        Page::new(items, received, first.as_deref())
    }

    fn album(&self, album: wire::Album) -> Option<Item> {
        Some(Item::Album(Box::new(map::album(self.source(), album)?)))
    }

    fn songs(&self, songs: Vec<wire::Song>) -> Vec<Item> {
        let songs = songs.into_iter();
        songs
            .filter_map(|song| map::track(self.source(), song))
            .map(|track| Item::Track(Box::new(track)))
            .collect()
    }

    async fn one_item(&self, key: &ItemKey) -> Result<Item, ProviderError> {
        self.check_key(key)?;
        let id = [("id", &*key.remote_id)];
        let item = match key.kind {
            ItemKind::Track => {
                let song = self.client.call("getSong", &id).await?.song;
                song.and_then(|song| self.songs(vec![song]).pop())
            }
            ItemKind::Album => {
                let album = self.client.call("getAlbum", &id).await?.album;
                album.and_then(|album| self.album(album))
            }
            ItemKind::Artist => {
                let artist = self.client.call("getArtist", &id).await?.artist;
                artist.and_then(|artist| self.artists(vec![artist]).items.pop())
            }
            ItemKind::Playlist | ItemKind::Genre => return Err(ErrorKind::Unsupported.into()),
        };
        let item = item.ok_or_else(|| bad("an answer without the item"))?;
        if item.key() == key {
            Ok(item)
        } else {
            Err(bad("an answer with another item"))
        }
    }

    async fn image(
        &self,
        artwork: &ArtworkRef,
        max_px: Option<u32>,
    ) -> Result<Box<dyn ByteStream>, ProviderError> {
        self.check_source(&artwork.source)?;
        let size = max_px.map(|size| size.max(1).to_string());
        let mut parameters = vec![("id", &*artwork.remote_id)];
        parameters.extend(size.as_deref().map(|size| ("size", size)));
        let limit = |request: rove_net::Request| request.max_bytes(MAX_ARTWORK_BYTES);
        let body = self.client.open("getCoverArt", &parameters, limit).await?;
        Ok(Box::new(FileStream::original(body)))
    }
}

fn now_ms() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| i64::try_from(now.as_millis()).unwrap_or(i64::MAX))
}

/// Whether the scan that ended here still shows what the server has.
fn is_current(ended: &Place, now: Option<&Mark>) -> bool {
    let (Some(then), Some(now)) = (&ended.mark, now) else {
        return false;
    };
    // A clock that was set back does not make it last longer.
    then.library() == now.library()
        && (0..TRUST_MARK_MS).contains(&now.at_ms.saturating_sub(then.at_ms))
}

fn batch(items: Vec<Item>, next: &Place) -> ChangeBatch {
    ChangeBatch {
        scan: ScanKind::Full,
        items,
        removed: Vec::new(),
        next: next.cursor(),
        more: next.step != Step::End,
    }
}

impl Catalogue for SubsonicProvider {
    fn changes(&self, after: Option<Cursor>, limit: u32) -> Fut<'_, ChangeBatch> {
        Box::pin(self.next_batch(after, limit))
    }

    fn item<'a>(&'a self, key: &'a ItemKey) -> Fut<'a, Item> {
        Box::pin(self.one_item(key))
    }

    fn artwork<'a>(
        &'a self,
        artwork: &'a ArtworkRef,
        max_px: Option<u32>,
    ) -> Fut<'a, Box<dyn ByteStream>> {
        Box::pin(self.image(artwork, max_px))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scan_is_trusted_for_a_day_while_the_server_finds_nothing_new() {
        let mark = |at_ms, scanned_ms, count| Mark {
            at_ms,
            scanned_ms,
            count,
        };
        let ended = Place::start_of(Step::End, Some(mark(1000, 5, 6)));
        let current = |now: Mark| is_current(&ended, Some(&now));
        assert!(current(mark(1000, 5, 6)));
        assert!(current(mark(999 + TRUST_MARK_MS, 5, 6)));
        assert!(!current(mark(1000 + TRUST_MARK_MS, 5, 6)));
        assert!(!current(mark(999, 5, 6)), "the clock was set back");
        assert!(!current(mark(2000, 6, 6)));
        assert!(!current(mark(2000, 5, 7)));
        assert!(!is_current(&ended, None));
        let unmarked = Place::start_of(Step::End, None);
        assert!(!is_current(&unmarked, Some(&mark(1000, 5, 6))));
    }
}
