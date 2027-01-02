//! Optional abilities. A provider returns only those its server really has.

use rove_types::{Album, Artist, ItemKey, Lyrics, Playlist, Rating, Track};

use crate::contract::Fut;

/// The optional parts of a provider. An absent field means "not supported".
#[derive(Clone, Copy, Default)]
pub struct Features<'a> {
    pub search: Option<&'a dyn Search>,
    pub favourites: Option<&'a dyn Favourites>,
    pub ratings: Option<&'a dyn Ratings>,
    pub playlists: Option<&'a dyn Playlists>,
    pub lyrics: Option<&'a dyn LyricsSource>,
    pub play_reports: Option<&'a dyn PlayReports>,
    pub remote_queue: Option<&'a dyn RemoteQueue>,
    pub similarity: Option<&'a dyn Similarity>,
}

/// The most results wanted for each kind. Zero leaves a kind out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchLimits {
    pub tracks: u32,
    pub albums: u32,
    pub artists: u32,
}

/// Results in the server's own order of relevance.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchHits {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
}

/// Search on the server, for libraries that are not synced yet.
pub trait Search: Send + Sync {
    /// `text` is what the user typed. The provider escapes it for its own protocol.
    fn search<'a>(&'a self, text: &'a str, limits: SearchLimits) -> Fut<'a, SearchHits>;
}

/// Starred tracks, albums and artists. Current stars arrive with the catalogue records.
pub trait Favourites: Send + Sync {
    /// Sets the wanted state, so repeating a call is harmless.
    fn set_favourite<'a>(&'a self, item: &'a ItemKey, favourite: bool) -> Fut<'a, ()>;
}

/// Ratings from 1 to 5. Current ratings arrive with the catalogue records.
pub trait Ratings: Send + Sync {
    /// `None` removes the rating. Repeating a call is harmless.
    fn set_rating<'a>(&'a self, item: &'a ItemKey, rating: Option<Rating>) -> Fut<'a, ()>;
}

/// A change to a playlist that keeps the rest as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaylistEdit {
    pub name: Option<String>,
    pub comment: Option<String>,
    /// Whether the other accounts of the server see it.
    pub public: Option<bool>,
    /// Zero-based positions before the edit, so that one of several equal tracks can be removed.
    pub remove: Vec<u32>,
    /// Added at the end, after the removals.
    pub append: Vec<ItemKey>,
}

/// Playlists kept on the server.
pub trait Playlists: Send + Sync {
    /// Every playlist this account can see, without tracks.
    fn list(&self) -> Fut<'_, Vec<Playlist>>;

    /// The tracks of one playlist, in order and with repeats.
    fn tracks<'a>(&'a self, playlist: &'a ItemKey) -> Fut<'a, Vec<Track>>;

    fn create<'a>(&'a self, name: &'a str, tracks: &'a [ItemKey]) -> Fut<'a, Playlist>;

    fn edit<'a>(&'a self, playlist: &'a ItemKey, edit: PlaylistEdit) -> Fut<'a, ()>;

    /// Replaces all tracks, which is how a new order is saved.
    fn replace_tracks<'a>(&'a self, playlist: &'a ItemKey, tracks: &'a [ItemKey]) -> Fut<'a, ()>;

    fn delete<'a>(&'a self, playlist: &'a ItemKey) -> Fut<'a, ()>;
}

/// Lyrics the server holds.
pub trait LyricsSource: Send + Sync {
    /// Every version the server has, for example one per language. Empty when there are none.
    fn lyrics<'a>(&'a self, track: &'a ItemKey) -> Fut<'a, Vec<Lyrics>>;
}

/// A finished listen that counts as a play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayReport {
    pub track: ItemKey,
    /// Unix milliseconds in UTC.
    pub started_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlayState {
    Starting,
    Playing,
    Paused,
    Stopped,
}

/// What this device is doing right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayingNow {
    pub track: ItemKey,
    pub state: PlayState,
    pub position_ms: u64,
}

/// Telling the server what was played.
pub trait PlayReports: Send + Sync {
    /// Live status. Never counts as a play. For a server that only knows "now playing", a provider
    /// sends `Starting` and `Playing` and answers the other states without a request.
    fn playing_now(&self, status: PlayingNow) -> Fut<'_, ()>;

    /// Counts finished plays, oldest first. May run long after the fact, from an offline queue.
    ///
    /// Either all are accepted or the call fails. After an unclear failure such as a timeout the
    /// server may have counted some, so the caller decides whether to risk a double count.
    fn submit<'a>(&'a self, plays: &'a [PlayReport]) -> Fut<'a, ()>;
}

/// The queue as this device wants it stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueSnapshot {
    pub tracks: Vec<ItemKey>,
    /// Zero-based index into `tracks`. An index stays right when a track appears twice.
    pub current: Option<u32>,
    pub position_ms: u64,
}

/// A queue stored earlier, possibly by another device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedQueue {
    pub queue: QueueSnapshot,
    /// Unix milliseconds in UTC, if the server says.
    pub changed_ms: Option<i64>,
    /// Name of the client that saved it, if the server says.
    pub changed_by: Option<String>,
}

/// One play queue per account, kept on the server so another device can continue.
pub trait RemoteQueue: Send + Sync {
    /// `None` when nothing was saved.
    fn load(&self) -> Fut<'_, Option<SavedQueue>>;

    /// Replaces the stored queue. An empty queue clears it.
    fn save<'a>(&'a self, queue: &'a QueueSnapshot) -> Fut<'a, ()>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct SimilarTrack {
    pub track: Track,
    /// From 0 to 1. Absent when the server only gives an order.
    pub score: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SimilarArtist {
    pub artist: Artist,
    /// From 0 to 1. Absent when the server only gives an order.
    pub score: Option<f32>,
}

/// The server's idea of what sounds alike. Only items in its own library, best first.
pub trait Similarity: Send + Sync {
    fn similar_tracks<'a>(&'a self, track: &'a ItemKey, limit: u32) -> Fut<'a, Vec<SimilarTrack>>;

    fn similar_artists<'a>(
        &'a self,
        artist: &'a ItemKey,
        limit: u32,
    ) -> Fut<'a, Vec<SimilarArtist>>;
}
