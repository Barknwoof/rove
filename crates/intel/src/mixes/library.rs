//! The library as mixes see it: every recording once, with how much the listener likes it.

use std::collections::{HashMap, HashSet};

use rove_db::repo::mixes::{self, Completion, Named, Song, Unfinished};
use rove_db::repo::stats::TASTE_HALF_LIFE_MS;
use rove_db::{DbError, rusqlite::Connection};

use super::{DAY_MS, Today};

/// An album with fewer tracks than this is a single.
pub(super) const ALBUM_TRACKS: usize = 3;
/// An album that was played this recently is not unfinished but being listened to.
const ALBUM_REST_MS: i64 = 14 * DAY_MS;
/// How far back sessions tell which songs go together.
const TOGETHER_MS: i64 = 365 * DAY_MS;

/// What a mark says about liking, where a play to the end says 1.
const SONG_STAR: f64 = 1.5;
const ALBUM_STAR: f64 = 0.5;
const ARTIST_STAR: f64 = 0.5;
/// By stars, from 1 to 5.
const RATINGS: [f64; 5] = [-3.0, -1.5, 0.0, 0.8, 1.5];
/// Below this a song is not chosen for the listener. One skip alone is not enough.
const DISLIKED: f64 = -0.75;
/// A shared genre says less about a song than a shared artist.
const GENRE_SHARE: f64 = 0.6;

/// What makes an unheard song likely to please.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Near {
    Artist(i64),
    Genre(i64),
}

pub(super) struct Library {
    pub today: Today,
    /// Every recording once, from the first source that has it.
    pub songs: Vec<Song>,
    /// The tracks of each album in playing order, by the row of the album.
    pub albums: HashMap<i64, Vec<Song>>,
    pub genre_names: HashMap<i64, String>,
    pub artist_names: HashMap<i64, Named>,
    /// From old to new.
    pub completions: Vec<Completion>,
    pub unfinished: Vec<Unfinished>,
    /// From 0 to 1, where 1 is the artist liked most. Only those that are liked.
    pub liked_artists: HashMap<i64, f64>,
    pub liked_genres: HashMap<i64, f64>,
}

impl Library {
    pub(super) fn read(conn: &Connection, today: Today) -> Result<Self, DbError> {
        let all = mixes::songs(conn)?;
        let before_ms = today.now_ms.saturating_sub(ALBUM_REST_MS);
        let least = u32::try_from(ALBUM_TRACKS).unwrap_or(u32::MAX);
        let mut library = Self {
            today,
            songs: Vec::new(),
            albums: HashMap::new(),
            genre_names: mixes::genre_names(conn)?,
            artist_names: mixes::artist_names(conn)?,
            completions: mixes::completions_since(conn, today.now_ms.saturating_sub(TOGETHER_MS))?,
            unfinished: mixes::unfinished(conn, before_ms, least)?,
            liked_artists: HashMap::new(),
            liked_genres: HashMap::new(),
        };
        library.fill(all);
        library.learn();
        Ok(library)
    }

    fn fill(&mut self, all: Vec<Song>) {
        let mut places: HashMap<i64, usize> = HashMap::new();
        for song in all {
            if let Some(album) = song.album {
                self.albums.entry(album).or_default().push(song.clone());
            }
            match places.get(&song.identity) {
                // A mark counts wherever it was made.
                Some(place) => {
                    let first = &mut self.songs[*place];
                    first.starred_ms = first.starred_ms.or(song.starred_ms);
                    first.rating = first.rating.or(song.rating);
                    first.album_starred |= song.album_starred;
                }
                None => {
                    places.insert(song.identity, self.songs.len());
                    self.songs.push(song);
                }
            }
        }
        for tracks in self.albums.values_mut() {
            tracks.sort_by_key(|song| (song.disc, song.number.is_none(), song.number, song.id));
        }
    }

    /// Works out which artists and genres are liked from the songs that are.
    fn learn(&mut self) {
        let mut artists: HashMap<i64, f64> = HashMap::new();
        let mut genres: HashMap<i64, f64> = HashMap::new();
        for song in &self.songs {
            let liking = self.liking(song);
            for artist in song.leads() {
                *artists.entry(*artist).or_default() += liking;
            }
            for genre in &song.genres {
                // A song with many genres says less about each.
                *genres.entry(*genre).or_default() += liking / song.genres.len() as f64;
            }
        }
        self.liked_artists = scaled(artists);
        self.liked_genres = scaled(genres);
    }

    /// How much the listener likes a song now. 0 is unknown, and below 0 is disliked.
    pub(super) fn liking(&self, song: &Song) -> f64 {
        let taste = song.heard.map_or(0.0, |heard| {
            let age = self.today.now_ms.saturating_sub(heard.taste_ms).max(0);
            heard.taste * 0.5_f64.powf(age as f64 / TASTE_HALF_LIFE_MS as f64)
        });
        let rating = song
            .rating
            .and_then(|stars| RATINGS.get(usize::from(stars).checked_sub(1)?))
            .copied();
        let star = |is: bool, worth: f64| if is { worth } else { 0.0 };
        let artist = song.leads().iter().any(|artist| self.starred(*artist));
        taste
            + rating.unwrap_or(0.0)
            + star(song.starred_ms.is_some(), SONG_STAR)
            + star(song.album_starred, ALBUM_STAR)
            + star(artist, ARTIST_STAR)
    }

    fn starred(&self, artist: i64) -> bool {
        self.artist_names
            .get(&artist)
            .is_some_and(|named| named.starred)
    }

    pub(super) fn welcome(&self, song: &Song) -> bool {
        self.liking(song) >= DISLIKED
    }

    /// A song that is first heard today stays unheard until tomorrow, so that it does not vanish from a mix while the
    /// mix is playing.
    pub(super) fn unheard(&self, song: &Song) -> bool {
        song.heard
            .is_none_or(|heard| heard.first_ms >= self.today.start_ms)
    }

    /// From 0 to 1: how near a song is to what the listener likes, and through what.
    pub(super) fn near(&self, song: &Song) -> Option<(f64, Near)> {
        let artist =
            best(&song.artists, &self.liked_artists).map(|(id, liking)| (liking, Near::Artist(id)));
        let genre = best(&song.genres, &self.liked_genres)
            .map(|(id, liking)| (liking * GENRE_SHARE, Near::Genre(id)));
        artist
            .into_iter()
            .chain(genre)
            .max_by(|a, b| a.0.total_cmp(&b.0))
    }

    pub(super) fn artist_name(&self, identity: i64) -> String {
        let named = self.artist_names.get(&identity);
        named.map(|named| named.name.clone()).unwrap_or_default()
    }

    pub(super) fn genre_name(&self, id: i64) -> String {
        self.genre_names.get(&id).cloned().unwrap_or_default()
    }

    /// Albums that are long enough to be one, without those that only repeat what another source has.
    pub(super) fn whole_albums(&self) -> Vec<i64> {
        let first: HashSet<i64> = self.songs.iter().map(|song| song.id).collect();
        let mut albums: Vec<i64> = self
            .albums
            .iter()
            .filter(|(_, tracks)| {
                let own = tracks.iter().filter(|song| first.contains(&song.id));
                own.count() >= ALBUM_TRACKS
            })
            .map(|(id, _)| *id)
            .collect();
        albums.sort_unstable();
        albums
    }
}

/// What the module needs to ask a song.
pub(super) trait Leads {
    /// The main artists, or everyone if none is called that.
    fn leads(&self) -> &[i64];
    /// The one that limits count, so that a mix is not full of one artist.
    fn lead(&self) -> Option<i64> {
        self.leads().first().copied()
    }
}

impl Leads for Song {
    fn leads(&self) -> &[i64] {
        match self.main_artists {
            0 => &self.artists,
            count => self.artists.get(..count).unwrap_or(&self.artists),
        }
    }
}

fn best(ids: &[i64], liked: &HashMap<i64, f64>) -> Option<(i64, f64)> {
    ids.iter()
        .filter_map(|id| Some((*id, *liked.get(id)?)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

fn scaled(mut sums: HashMap<i64, f64>) -> HashMap<i64, f64> {
    let most = sums.values().copied().fold(0.0, f64::max);
    sums.retain(|_, sum| *sum > 0.0);
    for sum in sums.values_mut() {
        *sum /= most;
    }
    sums
}
