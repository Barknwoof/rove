//! Views and the rows they return.

use rove_types::ArtworkRef;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TrackOrder {
    Title,
    RecentlyAdded,
    /// Only the favourites, the latest first.
    Favourites,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AlbumOrder {
    Title,
    /// By artist, then year.
    Artist,
    RecentlyAdded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ViewKind {
    Tracks {
        order: TrackOrder,
    },
    Albums {
        order: AlbumOrder,
    },
    Artists,
    /// An album in playing order.
    AlbumTracks {
        id: i64,
    },
    /// The albums of an artist, oldest first, then others with a song of the artist.
    ArtistAlbums {
        id: i64,
    },
    Playlists,
    /// What is in a playlist, in its order.
    PlaylistTracks {
        id: i64,
    },
    /// The playlists that Rove makes, in the order to show them. `PlaylistTracks` opens one.
    Mixes,
}

impl From<ViewKind> for rove_app::ViewKind {
    fn from(kind: ViewKind) -> Self {
        match kind {
            ViewKind::Tracks { order } => Self::Tracks(match order {
                TrackOrder::Title => rove_app::TrackOrder::Title,
                TrackOrder::RecentlyAdded => rove_app::TrackOrder::RecentlyAdded,
                TrackOrder::Favourites => rove_app::TrackOrder::Favourites,
            }),
            ViewKind::Albums { order } => Self::Albums(match order {
                AlbumOrder::Title => rove_app::AlbumOrder::Title,
                AlbumOrder::Artist => rove_app::AlbumOrder::Artist,
                AlbumOrder::RecentlyAdded => rove_app::AlbumOrder::RecentlyAdded,
            }),
            ViewKind::Artists => Self::Artists,
            ViewKind::AlbumTracks { id } => Self::AlbumTracks(id),
            ViewKind::ArtistAlbums { id } => Self::ArtistAlbums(id),
            ViewKind::Playlists => Self::Playlists,
            ViewKind::PlaylistTracks { id } => Self::PlaylistTracks(id),
            ViewKind::Mixes => Self::Mixes,
        }
    }
}

/// A view as it was when it was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ViewInfo {
    pub id: u64,
    pub version: u64,
    pub total: u32,
}

impl From<rove_app::ViewInfo> for ViewInfo {
    fn from(view: rove_app::ViewInfo) -> Self {
        Self {
            id: view.id.0,
            version: view.version,
            total: view.total,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PageAnswer {
    Page {
        version: u64,
        offset: u32,
        /// Size of the whole list.
        total: u32,
        rows: ViewRows,
    },
    /// The list moved. Drop the pages held and read again with this version.
    Stale { version: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ViewRows {
    Tracks { rows: Vec<TrackRow> },
    Albums { rows: Vec<AlbumRow> },
    Artists { rows: Vec<ArtistRow> },
    Playlists { rows: Vec<PlaylistRow> },
    Mixes { rows: Vec<MixRow> },
}

/// Which image to ask a source for.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Artwork {
    pub source_id: String,
    pub remote_id: String,
}

/// `key` names the item in commands and survives a restart. `id` is short and good for list
/// identity while the library is open.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TrackRow {
    pub id: i64,
    pub key: String,
    pub title: String,
    pub artist_text: String,
    pub album_id: Option<i64>,
    pub album_title: Option<String>,
    pub disc: u32,
    pub number: Option<u32>,
    /// Zero when unknown.
    pub duration_ms: u64,
    pub codec: Option<String>,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u16>,
    pub channels: Option<u16>,
    pub starred_ms: Option<i64>,
    /// 1 to 5.
    pub rating: Option<u8>,
    pub artwork: Option<Artwork>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AlbumRow {
    pub id: i64,
    pub key: String,
    pub title: String,
    pub artist_text: String,
    pub year: Option<i32>,
    pub original_year: Option<i32>,
    pub release_type: Option<String>,
    pub track_total: Option<u32>,
    pub starred_ms: Option<i64>,
    /// 1 to 5.
    pub rating: Option<u8>,
    pub artwork: Option<Artwork>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ArtistRow {
    pub id: i64,
    pub key: String,
    pub name: String,
    pub starred_ms: Option<i64>,
    /// 1 to 5.
    pub rating: Option<u8>,
    pub artwork: Option<Artwork>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PlaylistRow {
    pub id: i64,
    pub key: String,
    pub name: String,
    pub comment: Option<String>,
    /// Those that are in the library.
    pub track_count: u32,
    /// False when this account may not change it.
    pub editable: bool,
    /// Whether the other accounts of the server see it, if it says so.
    pub public: Option<bool>,
    pub artwork: Option<Artwork>,
}

/// What a mix is. The client has the words for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MixKind {
    /// What the listener likes, with unheard songs near it.
    ForYou,
    /// Heard to the end most often in the last 30 days.
    OnRepeat,
    /// Unheard songs near what the listener likes.
    Discovery,
    RecentlyAdded,
    /// Liked once, and not heard for half a year.
    ForgottenFavourites,
    MostPlayed,
    UnfinishedAlbums,
    /// Whole albums, drawn by lot.
    RandomAlbums,
    /// Songs of the artist in `subject`, and others like them.
    Artist,
    /// The genre is in `subject`.
    Genre,
    Decade {
        first_year: i32,
    },
}

/// A playlist that Rove makes. Nobody can change it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MixRow {
    /// Works wherever the id of a playlist does for reading and playing.
    pub id: i64,
    pub kind: MixKind,
    /// The name of the artist or genre it is about. Empty for other kinds.
    pub subject: String,
    pub track_count: u32,
    /// Up to four different covers.
    pub artwork: Vec<Artwork>,
}

impl From<rove_app::MixRow> for MixRow {
    fn from(row: rove_app::MixRow) -> Self {
        Self {
            id: row.id,
            kind: match row.kind {
                rove_app::MixKind::ForYou => MixKind::ForYou,
                rove_app::MixKind::OnRepeat => MixKind::OnRepeat,
                rove_app::MixKind::Discovery => MixKind::Discovery,
                rove_app::MixKind::RecentlyAdded => MixKind::RecentlyAdded,
                rove_app::MixKind::ForgottenFavourites => MixKind::ForgottenFavourites,
                rove_app::MixKind::MostPlayed => MixKind::MostPlayed,
                rove_app::MixKind::UnfinishedAlbums => MixKind::UnfinishedAlbums,
                rove_app::MixKind::RandomAlbums => MixKind::RandomAlbums,
                rove_app::MixKind::Artist(_) => MixKind::Artist,
                rove_app::MixKind::Genre(_) => MixKind::Genre,
                rove_app::MixKind::Decade(first_year) => MixKind::Decade { first_year },
            },
            subject: row.subject,
            track_count: row.track_count,
            artwork: convert(row.artwork),
        }
    }
}

impl From<ArtworkRef> for Artwork {
    fn from(artwork: ArtworkRef) -> Self {
        Self {
            source_id: artwork.source.into(),
            remote_id: artwork.remote_id.as_ref().to_owned(),
        }
    }
}

impl From<rove_app::TrackRow> for TrackRow {
    fn from(row: rove_app::TrackRow) -> Self {
        Self {
            id: row.id,
            key: row.key.into(),
            title: row.title,
            artist_text: row.artist_text,
            album_id: row.album_id,
            album_title: row.album_title,
            disc: row.disc,
            number: row.number,
            duration_ms: row.duration_ms,
            codec: row.codec,
            sample_rate_hz: row.sample_rate_hz,
            bit_depth: row.bit_depth,
            channels: row.channels,
            starred_ms: row.starred_ms,
            rating: row.rating.map(|rating| rating.stars()),
            artwork: row.artwork.map(Artwork::from),
        }
    }
}

impl From<rove_app::AlbumRow> for AlbumRow {
    fn from(row: rove_app::AlbumRow) -> Self {
        Self {
            id: row.id,
            key: row.key.into(),
            title: row.title,
            artist_text: row.artist_text,
            year: row.year,
            original_year: row.original_year,
            release_type: row.release_type,
            track_total: row.track_total,
            starred_ms: row.starred_ms,
            rating: row.rating.map(|rating| rating.stars()),
            artwork: row.artwork.map(Artwork::from),
        }
    }
}

impl From<rove_app::ArtistRow> for ArtistRow {
    fn from(row: rove_app::ArtistRow) -> Self {
        Self {
            id: row.id,
            key: row.key.into(),
            name: row.name,
            starred_ms: row.starred_ms,
            rating: row.rating.map(|rating| rating.stars()),
            artwork: row.artwork.map(Artwork::from),
        }
    }
}

impl From<rove_app::PlaylistRow> for PlaylistRow {
    fn from(row: rove_app::PlaylistRow) -> Self {
        Self {
            id: row.id,
            key: row.key.into(),
            name: row.name,
            comment: row.comment,
            track_count: row.track_count,
            editable: row.editable,
            public: row.public,
            artwork: row.artwork.map(Artwork::from),
        }
    }
}

fn convert<A, B: From<A>>(rows: Vec<A>) -> Vec<B> {
    rows.into_iter().map(B::from).collect()
}

impl From<rove_app::PageAnswer> for PageAnswer {
    fn from(answer: rove_app::PageAnswer) -> Self {
        let page = match answer {
            rove_app::PageAnswer::Page(page) => page,
            rove_app::PageAnswer::Stale { version } => return Self::Stale { version },
        };
        Self::Page {
            version: page.version,
            offset: page.offset,
            total: page.total,
            rows: match page.rows {
                rove_app::ViewRows::Tracks(rows) => ViewRows::Tracks {
                    rows: convert(rows),
                },
                rove_app::ViewRows::Albums(rows) => ViewRows::Albums {
                    rows: convert(rows),
                },
                rove_app::ViewRows::Playlists(rows) => ViewRows::Playlists {
                    rows: convert(rows),
                },
                rove_app::ViewRows::Mixes(rows) => ViewRows::Mixes {
                    rows: convert(rows),
                },
                rove_app::ViewRows::Artists(rows) => ViewRows::Artists {
                    rows: convert(rows),
                },
            },
        }
    }
}
