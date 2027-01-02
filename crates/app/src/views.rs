//! Lists that a client reads page by page.
//!
//! A view has a version. A page is read together with the version in one database snapshot, so all
//! pages a client holds for one version fit together. After a change, `page` answers `Stale`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use rove_db::repo::browse::{
    self, AlbumOrder, AlbumRow, ArtistRow, Page, Rows, TrackOrder, TrackRow,
};
use rove_db::repo::playlists::{self, PlaylistRow};
use rove_db::repo::revision::{self, Revisions};
use rove_db::{DbError, rusqlite::Connection};
use rove_intel::mixes::{self, MixRow};
use rove_types::RoveError;

use crate::lock;
use crate::session::Rove;

/// The most rows one page can hold.
pub const MAX_PAGE: u32 = browse::MAX_PAGE;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ViewId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewKind {
    Tracks(TrackOrder),
    Albums(AlbumOrder),
    /// By sort name.
    Artists,
    /// An album in playing order, by its [`AlbumRow::id`].
    AlbumTracks(i64),
    /// The albums of an artist, oldest first, then others with a song of the artist, by its [`ArtistRow::id`].
    ArtistAlbums(i64),
    /// By name.
    Playlists,
    /// What is in a playlist, in its order, by its [`PlaylistRow::id`].
    PlaylistTracks(i64),
    /// The playlists that Rove makes, in the order to show them. [`PlaylistTracks`](Self::PlaylistTracks) opens one.
    Mixes,
}

/// A view as it was when it was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewInfo {
    pub id: ViewId,
    pub version: u64,
    pub total: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PageAnswer {
    Page(ViewPage),
    /// The list moved. Drop the pages held and read again with this version.
    Stale {
        version: u64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewPage {
    pub version: u64,
    pub offset: u32,
    /// Size of the whole list.
    pub total: u32,
    pub rows: ViewRows,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ViewRows {
    Tracks(Vec<TrackRow>),
    Albums(Vec<AlbumRow>),
    Artists(Vec<ArtistRow>),
    Playlists(Vec<PlaylistRow>),
    Mixes(Vec<MixRow>),
}

impl ViewKind {
    /// Includes the other kinds whose data a row shows: a track shows its album's title and cover.
    fn version(self, revisions: Revisions) -> u64 {
        match self {
            Self::Tracks(_) | Self::AlbumTracks(_) => revisions.tracks.max(revisions.albums),
            Self::Albums(_) => revisions.albums,
            Self::Artists => revisions.artists,
            Self::ArtistAlbums(_) => {
                (revisions.albums.max(revisions.artists)).max(revisions.tracks)
            }
            Self::Playlists => revisions.playlists.max(revisions.tracks),
            // A mix shows covers of albums.
            Self::Mixes => (revisions.playlists.max(revisions.tracks)).max(revisions.albums),
            Self::PlaylistTracks(_) => {
                (revisions.playlists.max(revisions.tracks)).max(revisions.albums)
            }
        }
    }

    fn read(self, conn: &Connection, page: Page) -> Result<(u32, ViewRows), DbError> {
        fn pack<T>(rows: Rows<T>, wrap: fn(Vec<T>) -> ViewRows) -> (u32, ViewRows) {
            (rows.total, wrap(rows.rows))
        }
        /// For lists that are short enough to be read as a whole.
        fn cut<T>(rows: Vec<T>, page: Page) -> Rows<T> {
            let total = u32::try_from(rows.len()).unwrap_or(u32::MAX);
            let rows = rows.into_iter().skip(page.offset as usize);
            Rows {
                rows: rows.take(page.limit as usize).collect(),
                total,
            }
        }
        Ok(match self {
            Self::AlbumTracks(id) => {
                pack(cut(browse::album_tracks(conn, id)?, page), ViewRows::Tracks)
            }
            Self::ArtistAlbums(id) => pack(
                cut(browse::artist_albums(conn, id)?, page),
                ViewRows::Albums,
            ),
            Self::Tracks(order) => pack(browse::tracks(conn, order, page)?, ViewRows::Tracks),
            Self::Albums(order) => pack(browse::albums(conn, order, page)?, ViewRows::Albums),
            Self::Artists => pack(browse::artists(conn, page)?, ViewRows::Artists),
            Self::Mixes => pack(cut(mixes::list(conn)?, page), ViewRows::Mixes),
            Self::Playlists => pack(playlists::list(conn, page)?, ViewRows::Playlists),
            Self::PlaylistTracks(id) => pack(playlists::tracks(conn, id, page)?, ViewRows::Tracks),
        })
    }
}

#[derive(Default)]
pub(crate) struct Views {
    last: AtomicU64,
    open: Mutex<HashMap<ViewId, ViewKind>>,
}

impl Rove {
    /// Close the view when its screen goes away.
    pub fn open_view(&self, kind: ViewKind) -> Result<ViewInfo, RoveError> {
        let nothing = Page {
            offset: 0,
            limit: 0,
        };
        let (version, total) = self.db.read(|conn| {
            let version = kind.version(revision::get(conn)?);
            Ok((version, kind.read(conn, nothing)?.0))
        })?;
        let id = ViewId(self.views.last.fetch_add(1, Ordering::Relaxed) + 1);
        lock(&self.views.open).insert(id, kind);
        Ok(ViewInfo { id, version, total })
    }

    /// Reads up to `limit` rows, which must be 1 to [`MAX_PAGE`]. An offset past the end gives an
    /// empty page.
    pub fn page(
        &self,
        view: ViewId,
        version: u64,
        offset: u32,
        limit: u32,
    ) -> Result<PageAnswer, RoveError> {
        if limit == 0 || limit > MAX_PAGE {
            return Err(RoveError::InvalidInput { what: "page limit" });
        }
        let kind = lock(&self.views.open).get(&view).copied();
        let kind = kind.ok_or(RoveError::NotFound { what: "view" })?;
        let answer = self.db.read(|conn| {
            let current = kind.version(revision::get(conn)?);
            if current != version {
                return Ok(PageAnswer::Stale { version: current });
            }
            let (total, rows) = kind.read(conn, Page { offset, limit })?;
            Ok(PageAnswer::Page(ViewPage {
                version,
                offset,
                total,
                rows,
            }))
        })?;
        Ok(answer)
    }

    /// Closing a view twice does nothing. Does not block.
    pub fn close_view(&self, view: ViewId) {
        lock(&self.views.open).remove(&view);
    }
}
