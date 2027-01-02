//! Reading the whole library.
//!
//! The API has no list of changes, so every run is a full scan. See docs/PROJECT_STATUS.md.

use futures_util::{StreamExt, stream};
use rove_provider::{
    ByteStream, Catalogue, ChangeBatch, Cursor, ErrorKind, Fut, ProviderError, ScanKind,
};
use rove_types::{ArtworkRef, Item, ItemKey, ItemKind};

use crate::SubsonicProvider;
use crate::cursor::{Place, Step};
use crate::map;
use crate::stream::FileStream;
use crate::wire;

/// The most that the API allows for a list of albums. Used for every page.
const MAX_PAGE: u32 = 500;
/// Albums that the walk asks for at the same time. `rove-net` allows four connections, and one of
/// them should stay free for the music.
const WALK_TOGETHER: usize = 3;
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
        let mut place = match place.filter(|place| place.step != Step::End) {
            Some(place) => place,
            None if self.client.server().await?.open_subsonic => Place::start_of(Step::Artists),
            None => Place::start_of(Step::WalkArtists),
        };
        loop {
            let page = match place.step {
                Step::End => return Ok(batch(Vec::new(), &place)),
                Step::WalkArtists => self.all_artists().await?,
                Step::WalkAlbums => self.walk_albums(place.offset, limit).await?,
                step => self.search_all(step, place.offset, limit).await?,
            };
            // Servers may give less than was asked for, so only an empty page is the end.
            if page.received == 0 {
                place = Place::start_of(match place.step {
                    Step::Artists => Step::Albums,
                    Step::Albums => Step::Songs,
                    // No songs at all: perhaps the server does not know the empty search after all.
                    // An empty library looks the same in the walk, only then it is certain.
                    Step::Songs if place.offset == 0 => Step::WalkArtists,
                    Step::WalkArtists => Step::WalkAlbums,
                    _ => Step::End,
                });
                continue;
            }
            if place.step == Step::WalkArtists {
                let next = Place::start_of(Step::WalkAlbums);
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
