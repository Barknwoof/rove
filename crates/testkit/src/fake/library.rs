//! The music a fake provider holds.

use std::collections::HashMap;
use std::sync::Arc;

use rove_types::{
    Album, AlbumRef, Artist, ArtistCredit, ArtworkRef, AudioFormat, CreditRole, Item, ItemKey,
    ItemKind, LyricLine, Lyrics, Playlist, SourceId, Track,
};

const TRACKS_PER_ALBUM: usize = 4;
const ALBUMS_PER_ARTIST: usize = 2;

/// Made-up music. Fill the fields as a test needs them before giving it to a provider.
#[derive(Clone, Debug)]
pub struct FakeLibrary {
    pub source: SourceId,
    /// Artists, albums and tracks in any order.
    pub items: Vec<Item>,
    pub playlists: Vec<(Playlist, Vec<ItemKey>)>,
    /// By the remote id of the artwork.
    pub artwork: HashMap<Arc<str>, Vec<u8>>,
    /// By the remote id of the track.
    pub audio: HashMap<Arc<str>, Vec<u8>>,
    /// By the remote id of the track.
    pub lyrics: HashMap<Arc<str>, Vec<Lyrics>>,
}

impl FakeLibrary {
    pub fn empty(source: SourceId) -> Self {
        Self {
            source,
            items: Vec::new(),
            playlists: Vec::new(),
            artwork: HashMap::new(),
            audio: HashMap::new(),
            lyrics: HashMap::new(),
        }
    }

    /// Enough of everything for the contract suite.
    pub fn small(source: SourceId) -> Self {
        Self::with_tracks(source, 12)
    }

    /// `count` tracks with their albums, artists, images and audio, one playlist, and lyrics for
    /// the first track.
    pub fn with_tracks(source: SourceId, count: usize) -> Self {
        let mut library = Self::empty(source);
        for number in 0..count {
            library.add_track(number);
        }
        let tracks = library.keys(ItemKind::Track);
        if let [first, second, ..] = tracks.as_slice() {
            // A repeated track, because servers allow it.
            let members = vec![first.clone(), second.clone(), first.clone()];
            let playlist = Playlist {
                key: library.key(ItemKind::Playlist, "pl-1"),
                name: "Evening".to_owned(),
                comment: None,
                track_count: Some(3),
                updated_ms: None,
                editable: true,
                public: Some(false),
                artwork: None,
            };
            library.playlists.push((playlist, members));
            library
                .lyrics
                .insert(Arc::clone(&first.remote_id), vec![timed(), untimed()]);
        }
        library
    }

    /// The remote ids hold separators and other scripts on purpose, because servers use such ids.
    fn add_track(&mut self, number: usize) {
        let album = number / TRACKS_PER_ALBUM;
        let artist = album / ALBUMS_PER_ARTIST;
        let artist_key = self.key(ItemKind::Artist, &format!("ar:{artist}"));
        let album_key = self.key(ItemKind::Album, &format!("al/{album} ü"));
        let artist_name = format!("Artist {artist}");
        let album_title = format!("Album {album}");
        let credit = ArtistCredit {
            key: Some(artist_key.clone()),
            name: artist_name.clone(),
            role: CreditRole::Main,
        };
        let artwork = ArtworkRef {
            source: self.source.clone(),
            remote_id: format!("cover-{album}").into(),
        };
        if number.is_multiple_of(TRACKS_PER_ALBUM) {
            if album.is_multiple_of(ALBUMS_PER_ARTIST) {
                let artist = Artist::new(artist_key, &artist_name);
                self.items.push(Item::Artist(Box::new(artist)));
            }
            let new = Album::new(album_key.clone(), &album_title, &artist_name);
            self.items.push(Item::Album(Box::new(Album {
                credits: vec![credit.clone()],
                year: Some(1990 + i32::try_from(album % 30).unwrap_or(0)),
                artwork: Some(artwork.clone()),
                ..new
            })));
            self.artwork
                .insert(Arc::clone(&artwork.remote_id), bytes(album, 3_001));
        }
        let key = self.key(ItemKind::Track, &format!("tr:{number}:曲"));
        let audio = bytes(number, 10_007 + number % 13);
        let track = Track::new(key.clone(), format!("Song {number:05}"), artist_name);
        self.items.push(Item::Track(Box::new(Track {
            credits: vec![credit],
            album: Some(AlbumRef {
                key: album_key,
                title: album_title,
            }),
            number: u32::try_from(number % TRACKS_PER_ALBUM + 1).ok(),
            duration_ms: 180_000,
            format: AudioFormat {
                codec: Some("flac".to_owned()),
                size_bytes: u64::try_from(audio.len()).ok(),
                ..AudioFormat::default()
            },
            ..track
        })));
        self.audio.insert(key.remote_id, audio);
    }

    pub fn key(&self, kind: ItemKind, remote_id: &str) -> ItemKey {
        ItemKey::new(self.source.clone(), kind, remote_id)
    }

    /// The keys of all items of one kind, in the order they were added.
    pub fn keys(&self, kind: ItemKind) -> Vec<ItemKey> {
        let keys = self.items.iter().map(Item::key);
        keys.filter(|key| key.kind == kind).cloned().collect()
    }
}

/// Different for every seed and never periodic in a power of two, so that a wrong offset shows.
fn bytes(seed: usize, length: usize) -> Vec<u8> {
    (0..length)
        .map(|at| ((at * 31 + at / 251 + seed * 7) % 251) as u8)
        .collect()
}

fn timed() -> Lyrics {
    let line = |start_ms, text: &str| LyricLine {
        start_ms: Some(start_ms),
        text: text.to_owned(),
    };
    Lyrics {
        lang: Some("en".to_owned()),
        synced: true,
        lines: vec![line(0, "First line"), line(4_000, "Second line")],
    }
}

fn untimed() -> Lyrics {
    let line = |text: &str| LyricLine {
        start_ms: None,
        text: text.to_owned(),
    };
    Lyrics {
        lang: None,
        synced: false,
        lines: vec![line("Erste Zeile"), line("Zweite Zeile")],
    }
}
