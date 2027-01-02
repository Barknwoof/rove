//! Reading the catalogue for lists and screens.
//!
//! Every order ends in the row id, so pages never overlap or skip while the data is unchanged.
//! Items of a disabled source are left out of lists.

use rove_types::{ArtworkRef, ItemKey, ItemKind, Rating, ReplayGain, SourceId};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::sources::read_id;
use crate::DbError;

/// The most rows one page returns.
pub const MAX_PAGE: u32 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub offset: u32,
    /// Values above [`MAX_PAGE`] are lowered to it.
    pub limit: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rows<T> {
    pub rows: Vec<T>,
    /// Size of the whole list.
    pub total: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackOrder {
    Title,
    /// Newest first. Tracks without a date come last.
    RecentlyAdded,
    /// Only the favourites, the latest first.
    Favourites,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlbumOrder {
    Title,
    /// By artist, then year.
    Artist,
    /// Newest first. Albums without a date come last.
    RecentlyAdded,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackRow {
    pub id: i64,
    pub key: ItemKey,
    pub identity: i64,
    pub title: String,
    pub artist_text: String,
    pub album_id: Option<i64>,
    pub album_title: Option<String>,
    pub album_identity: Option<i64>,
    pub disc: u32,
    pub number: Option<u32>,
    pub duration_ms: u64,
    pub codec: Option<String>,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u16>,
    pub channels: Option<u16>,
    pub replay_gain: ReplayGain,
    pub starred_ms: Option<i64>,
    pub rating: Option<Rating>,
    /// It plays without its server.
    pub downloaded: bool,
    /// The album's cover.
    pub artwork: Option<ArtworkRef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumRow {
    pub id: i64,
    pub key: ItemKey,
    pub identity: i64,
    pub title: String,
    pub artist_text: String,
    pub year: Option<i32>,
    pub original_year: Option<i32>,
    pub release_type: Option<String>,
    pub track_total: Option<u32>,
    pub starred_ms: Option<i64>,
    pub rating: Option<Rating>,
    pub artwork: Option<ArtworkRef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistRow {
    pub id: i64,
    pub key: ItemKey,
    pub identity: i64,
    pub name: String,
    pub starred_ms: Option<i64>,
    pub rating: Option<Rating>,
    pub artwork: Option<ArtworkRef>,
}

// What services say, in `fact`, only fills in what the source leaves open.
const TRACK: &str = "SELECT s.uid, t.remote_id, w.origin_ref, t.id, t.identity_id, t.title,
    t.artist_text, t.album_id, a.title, a.identity_id, t.disc, t.number, t.duration_ms, t.codec,
    t.sample_rate, t.bit_depth, t.channels, t.rg_track_gain, t.rg_track_peak, t.rg_album_gain,
    t.rg_album_peak, t.starred_ms, t.rating, EXISTS (SELECT 1 FROM download d
      WHERE d.source_id = t.source_id AND d.remote_id = t.remote_id AND d.state = 'done'),
    iif(a.artwork_id IS NULL, (SELECT f.value_json ->> '$' FROM fact f
      WHERE f.identity_id = a.identity_id AND f.field = 'cover'), NULL) AS cover
  FROM track t JOIN source s ON s.id = t.source_id LEFT JOIN album a ON a.id = t.album_id
  LEFT JOIN artwork w ON w.id = a.artwork_id AND w.origin = 'source:' || s.uid";

const ALBUM: &str = "SELECT s.uid, a.remote_id, w.origin_ref, a.id, a.identity_id, a.title,
    a.artist_text, a.year,
    coalesce(a.original_year, (SELECT f.value_json ->> '$' FROM fact f
      WHERE f.identity_id = a.identity_id AND f.field = 'original_year')),
    coalesce(a.release_type, (SELECT f.value_json ->> '$' FROM fact f
      WHERE f.identity_id = a.identity_id AND f.field = 'release_type')),
    a.track_total, a.starred_ms, a.rating,
    iif(a.artwork_id IS NULL, (SELECT f.value_json ->> '$' FROM fact f
      WHERE f.identity_id = a.identity_id AND f.field = 'cover'), NULL) AS cover
  FROM album a JOIN source s ON s.id = a.source_id
  LEFT JOIN artwork w ON w.id = a.artwork_id AND w.origin = 'source:' || s.uid";

const ARTIST: &str = "SELECT s.uid, r.remote_id, w.origin_ref, r.id, r.identity_id, r.name,
    r.starred_ms, r.rating
  FROM artist r JOIN source s ON s.id = r.source_id
  LEFT JOIN artwork w ON w.id = r.artwork_id AND w.origin = 'source:' || s.uid";

fn track_order(order: TrackOrder) -> &'static str {
    match order {
        TrackOrder::Title => "t.sort_title, t.id",
        TrackOrder::RecentlyAdded => "t.added_ms DESC, t.id DESC",
        TrackOrder::Favourites => "t.starred_ms DESC, t.id DESC",
    }
}

/// Which tracks a list has, as a condition.
fn track_filter(order: TrackOrder) -> &'static str {
    match order {
        TrackOrder::Title | TrackOrder::RecentlyAdded => "TRUE",
        TrackOrder::Favourites => "t.starred_ms IS NOT NULL",
    }
}

pub fn tracks(conn: &Connection, order: TrackOrder, page: Page) -> Result<Rows<TrackRow>, DbError> {
    let filter = track_filter(order);
    paged(
        conn,
        "track t",
        filter,
        TRACK,
        track_order(order),
        page,
        read_track,
    )
}

/// The whole list that [`tracks`] pages through, in one go, for playing it.
pub fn all_tracks(conn: &Connection, order: TrackOrder) -> Result<Vec<TrackRow>, DbError> {
    let mut query = conn.prepare_cached(&format!(
        "{TRACK} WHERE t.source_id IN (SELECT id FROM source WHERE enabled = 1) AND {} ORDER BY {}",
        track_filter(order),
        track_order(order)
    ))?;
    Ok(query.query_map([], read_track)?.collect::<Result<_, _>>()?)
}

pub fn albums(conn: &Connection, order: AlbumOrder, page: Page) -> Result<Rows<AlbumRow>, DbError> {
    let order = match order {
        AlbumOrder::Title => "a.sort_title, a.id",
        AlbumOrder::Artist => {
            "a.artist_text COLLATE NOCASE, coalesce(a.original_year, a.year), a.sort_title, a.id"
        }
        AlbumOrder::RecentlyAdded => "a.added_ms DESC, a.id DESC",
    };
    paged(conn, "album a", "TRUE", ALBUM, order, page, read_album)
}

/// Artists by sort name.
pub fn artists(conn: &Connection, page: Page) -> Result<Rows<ArtistRow>, DbError> {
    paged(
        conn,
        "artist r",
        "TRUE",
        ARTIST,
        "r.sort_name, r.id",
        page,
        read_artist,
    )
}

/// The tracks of an album in playing order.
pub fn album_tracks(conn: &Connection, album: i64) -> Result<Vec<TrackRow>, DbError> {
    let filter =
        "WHERE t.album_id = ?1 ORDER BY t.disc, t.number IS NULL, t.number, t.sort_title, t.id";
    many(conn, TRACK, filter, album, read_track)
}

/// The tracks of a playlist in its order. A negative `limit` is none.
pub(super) fn playlist_tracks(
    conn: &Connection,
    playlist: i64,
    limit: i64,
    offset: u32,
) -> Result<Vec<TrackRow>, DbError> {
    let mut query = conn.prepare_cached(&format!(
        "{TRACK} JOIN playlist_item i ON i.track_id = t.id
         WHERE i.playlist_id = ?1 ORDER BY i.position LIMIT ?2 OFFSET ?3"
    ))?;
    let rows = query.query_map(params![playlist, limit, offset], read_track)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The albums of an artist, oldest first, then those of others that have a song with the artist.
pub fn artist_albums(conn: &Connection, artist: i64) -> Result<Vec<AlbumRow>, DbError> {
    let filter = "WHERE a.id IN (SELECT album_id FROM album_artist WHERE artist_id = ?1
          UNION SELECT t.album_id FROM track_artist x JOIN track t ON t.id = x.track_id WHERE x.artist_id = ?1)
        ORDER BY a.id NOT IN (SELECT album_id FROM album_artist WHERE artist_id = ?1),
          coalesce(a.original_year, a.year), a.sort_title, a.id";
    many(conn, ALBUM, filter, artist, read_album)
}

pub fn track(conn: &Connection, id: i64) -> Result<Option<TrackRow>, DbError> {
    one(conn, TRACK, "WHERE t.id = ?1", params![id], read_track)
}

pub fn album(conn: &Connection, id: i64) -> Result<Option<AlbumRow>, DbError> {
    one(conn, ALBUM, "WHERE a.id = ?1", params![id], read_album)
}

pub fn artist(conn: &Connection, id: i64) -> Result<Option<ArtistRow>, DbError> {
    one(conn, ARTIST, "WHERE r.id = ?1", params![id], read_artist)
}

/// Finds a track by its name at the source, for example when a queue is restored.
pub fn track_by_key(conn: &Connection, key: &ItemKey) -> Result<Option<TrackRow>, DbError> {
    if key.kind != ItemKind::Track {
        return Ok(None);
    }
    let filter = "WHERE s.uid = ?1 AND t.remote_id = ?2";
    one(
        conn,
        TRACK,
        filter,
        params![key.source.as_str(), &*key.remote_id],
        read_track,
    )
}

/// `table` holds a table and its alias. All text arguments are constants of this module.
fn paged<T>(
    conn: &Connection,
    table: &str,
    filter: &str,
    select: &str,
    order: &str,
    page: Page,
    read: fn(&Row<'_>) -> Result<T, rusqlite::Error>,
) -> Result<Rows<T>, DbError> {
    let alias = table.rsplit(' ').next().unwrap_or(table);
    let visible =
        format!("{alias}.source_id IN (SELECT id FROM source WHERE enabled = 1) AND {filter}");
    let total = conn
        .prepare_cached(&format!("SELECT count(*) FROM {table} WHERE {visible}"))?
        .query_row([], |row| row.get(0))?;
    // The inner query finds the ids alone, so skipped rows cost no joins.
    let mut query = conn.prepare_cached(&format!(
        "{select} WHERE {alias}.id IN (SELECT {alias}.id FROM {table} WHERE {visible}
           ORDER BY {order} LIMIT ?1 OFFSET ?2) ORDER BY {order}"
    ))?;
    let rows = query
        .query_map([page.limit.min(MAX_PAGE), page.offset], read)?
        .collect::<Result<_, _>>()?;
    Ok(Rows { rows, total })
}

fn many<T>(
    conn: &Connection,
    select: &str,
    filter: &str,
    id: i64,
    read: fn(&Row<'_>) -> Result<T, rusqlite::Error>,
) -> Result<Vec<T>, DbError> {
    let mut query = conn.prepare_cached(&format!("{select} {filter}"))?;
    Ok(query.query_map([id], read)?.collect::<Result<_, _>>()?)
}

fn one<T>(
    conn: &Connection,
    select: &str,
    filter: &str,
    values: &[&dyn rusqlite::ToSql],
    read: fn(&Row<'_>) -> Result<T, rusqlite::Error>,
) -> Result<Option<T>, DbError> {
    let mut query = conn.prepare_cached(&format!("{select} {filter}"))?;
    Ok(query.query_row(values, read).optional()?)
}

/// Reads the three columns every query starts with.
fn read_names(
    row: &Row<'_>,
    kind: ItemKind,
) -> Result<(ItemKey, Option<ArtworkRef>), rusqlite::Error> {
    let source: SourceId = read_id(row, 0)?;
    let artwork = row
        .get::<_, Option<String>>(2)?
        .map(|remote_id| ArtworkRef {
            source: source.clone(),
            remote_id: remote_id.into(),
        });
    Ok((
        ItemKey::new(source, kind, row.get::<_, String>(1)?),
        artwork,
    ))
}

/// The cover of a service, for an album without one.
fn read_cover(row: &Row<'_>) -> Result<Option<ArtworkRef>, rusqlite::Error> {
    let id: Option<String> = row.get("cover")?;
    let source = SourceId::new(super::facts::COVER_SOURCE).ok();
    Ok(id.zip(source).map(|(id, source)| ArtworkRef {
        source,
        remote_id: id.into(),
    }))
}

fn read_rating(row: &Row<'_>, column: usize) -> Result<Option<Rating>, rusqlite::Error> {
    Ok(row.get::<_, Option<u8>>(column)?.and_then(Rating::new))
}

fn read_track(row: &Row<'_>) -> Result<TrackRow, rusqlite::Error> {
    let (key, artwork) = read_names(row, ItemKind::Track)?;
    Ok(TrackRow {
        id: row.get(3)?,
        key,
        identity: row.get(4)?,
        title: row.get(5)?,
        artist_text: row.get(6)?,
        album_id: row.get(7)?,
        album_title: row.get(8)?,
        album_identity: row.get(9)?,
        disc: row.get(10)?,
        number: row.get(11)?,
        duration_ms: row.get::<_, i64>(12)?.unsigned_abs(),
        codec: row.get(13)?,
        sample_rate_hz: row.get(14)?,
        bit_depth: row.get(15)?,
        channels: row.get(16)?,
        replay_gain: ReplayGain {
            track_gain: row.get(17)?,
            track_peak: row.get(18)?,
            album_gain: row.get(19)?,
            album_peak: row.get(20)?,
        },
        starred_ms: row.get(21)?,
        rating: read_rating(row, 22)?,
        downloaded: row.get(23)?,
        artwork: artwork.or(read_cover(row)?),
    })
}

fn read_album(row: &Row<'_>) -> Result<AlbumRow, rusqlite::Error> {
    let (key, artwork) = read_names(row, ItemKind::Album)?;
    Ok(AlbumRow {
        id: row.get(3)?,
        key,
        identity: row.get(4)?,
        title: row.get(5)?,
        artist_text: row.get(6)?,
        year: row.get(7)?,
        original_year: row.get(8)?,
        release_type: row.get(9)?,
        track_total: row.get(10)?,
        starred_ms: row.get(11)?,
        rating: read_rating(row, 12)?,
        artwork: artwork.or(read_cover(row)?),
    })
}

fn read_artist(row: &Row<'_>) -> Result<ArtistRow, rusqlite::Error> {
    let (key, artwork) = read_names(row, ItemKind::Artist)?;
    Ok(ArtistRow {
        id: row.get(3)?,
        key,
        identity: row.get(4)?,
        name: row.get(5)?,
        starred_ms: row.get(6)?,
        rating: read_rating(row, 7)?,
        artwork,
    })
}
