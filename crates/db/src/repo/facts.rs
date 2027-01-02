//! What outside services say about music. It stands next to the catalogue and never in it, so that forgetting a service
//! undoes everything that came from it.

use std::collections::BTreeSet;

use rove_types::ItemKind;
use rusqlite::{Connection, OptionalExtension, params};

use super::revision;
use super::text::genre_key;
use crate::{DbError, WriteTx};

/// Fields of an album.
pub const RELEASE_GROUP: &str = "release_group";
pub const ORIGINAL_YEAR: &str = "original_year";
pub const RELEASE_TYPE: &str = "release_type";
pub const LABEL: &str = "label";
/// The id of a cover at the Cover Art Archive.
pub const COVER: &str = "cover";
/// A field of an artist.
pub const MBID: &str = "mbid";
/// A field of albums and artists: an array of `{"name", "key", "votes"}`, where `key` is made like `genre.name_key`.
pub const GENRES: &str = "genres";

/// The source in the `ArtworkRef` of such a cover. Ids of real sources are longer.
pub const COVER_SOURCE: &str = Origin::CoverArtArchive.as_str();

/// The service that said it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    MusicBrainz,
    CoverArtArchive,
    Lrclib,
}

impl Origin {
    pub const ALL: [Self; 3] = [Self::MusicBrainz, Self::CoverArtArchive, Self::Lrclib];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MusicBrainz => "musicbrainz",
            Self::CoverArtArchive => "coverartarchive",
            Self::Lrclib => "lrclib",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Note {
    pub origin: Origin,
    /// From 0 to 1.
    pub confidence: f64,
    pub now_ms: i64,
}

pub fn put_text(
    tx: &WriteTx<'_>,
    identity: i64,
    field: &str,
    text: &str,
    note: Note,
) -> Result<(), DbError> {
    put(tx, identity, field, "json_quote(?4)", &text, note)
}

pub fn put_year(tx: &WriteTx<'_>, album: i64, year: i32, note: Note) -> Result<(), DbError> {
    put(tx, album, ORIGINAL_YEAR, "json_quote(?4)", &year, note)
}

/// Names and votes, the best first. No genres leave an empty list, which says that there was an answer.
pub fn put_genres(
    tx: &WriteTx<'_>,
    identity: i64,
    genres: &[(&str, u32)],
    note: Note,
) -> Result<(), DbError> {
    let mut list = "[]".to_owned();
    let mut add = tx.prepare_cached(
        "SELECT json_insert(?1, '$[#]', json_object('name', ?2, 'key', ?3, 'votes', ?4))",
    )?;
    for (name, votes) in genres {
        list = add.query_row(params![list, name, genre_key(name), votes], |row| {
            row.get(0)
        })?;
    }
    put(tx, identity, GENRES, "?4", &list, note)
}

/// `json` is the SQL that makes JSON of the value, a constant of this module.
fn put(
    tx: &WriteTx<'_>,
    identity: i64,
    field: &str,
    json: &str,
    value: &dyn rusqlite::ToSql,
    note: Note,
) -> Result<(), DbError> {
    tx.prepare_cached(&format!(
        "INSERT INTO fact(identity_id, field, origin, value_json, confidence, fetched_ms)
         VALUES (?1, ?2, ?3, {json}, ?5, ?6)
         ON CONFLICT(identity_id, field, origin) DO UPDATE SET value_json = excluded.value_json,
           confidence = excluded.confidence, fetched_ms = excluded.fetched_ms"
    ))?
    .execute(params![
        identity,
        field,
        note.origin.as_str(),
        value,
        note.confidence,
        note.now_ms
    ])?;
    Ok(())
}

/// A fact that is text or a number, as text.
pub fn text(conn: &Connection, identity: i64, field: &str) -> Result<Option<String>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT CAST(value_json ->> '$' AS TEXT) FROM fact WHERE identity_id = ?1 AND field = ?2
         ORDER BY confidence DESC LIMIT 1",
    )?;
    Ok(query
        .query_row(params![identity, field], |row| row.get(0))
        .optional()?)
}

/// Genres that services gave an album or artist, the best first.
pub fn genres(conn: &Connection, identity: i64) -> Result<Vec<String>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT j.value ->> 'name' FROM fact f, json_each(f.value_json) j
         WHERE f.identity_id = ?1 AND f.field = 'genres' ORDER BY f.origin, j.key",
    )?;
    let rows = query.query_map([identity], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The genres and the label of an album, by its row. Tags and the server come first; services fill in what they leave
/// open.
pub fn album_details(
    conn: &Connection,
    album: i64,
) -> Result<(Vec<String>, Option<String>), DbError> {
    let found = conn
        .prepare_cached("SELECT identity_id, label FROM album WHERE id = ?1")?
        .query_row([album], |row| {
            Ok((row.get(0)?, row.get::<_, Option<String>>(1)?))
        })
        .optional()?;
    let (identity, own_label) = found.ok_or(DbError::NotFound("album"))?;
    let mut query = conn.prepare_cached(
        "SELECT g.name FROM track t JOIN track_genre x ON x.track_id = t.id JOIN genre g ON g.id = x.genre_id
         WHERE t.album_id = ?1 GROUP BY g.id ORDER BY count(*) DESC, g.name",
    )?;
    let rows = query.query_map([album], |row| row.get(0))?;
    let mut names: Vec<String> = rows.collect::<Result<_, _>>()?;
    if names.is_empty() {
        names = genres(conn, identity)?;
    }
    let label = match own_label.filter(|label| !label.is_empty()) {
        Some(label) => Some(label),
        None => text(conn, identity, LABEL)?,
    };
    Ok((names, label))
}

/// Raises the revisions of everything that shows facts, so that lists are read again. Once for many facts, as every
/// call makes clients read what they show.
pub fn announce(tx: &WriteTx<'_>) -> Result<(), DbError> {
    let kinds = BTreeSet::from([ItemKind::Track, ItemKind::Album, ItemKind::Artist]);
    revision::bump(tx, &kinds)
}

/// Removes all that a service said, and what it was asked.
pub fn forget(tx: &WriteTx<'_>, origin: Origin) -> Result<(), DbError> {
    for sql in [
        "DELETE FROM fact WHERE origin = ?1",
        "DELETE FROM lyrics WHERE origin = ?1",
        "DELETE FROM lookup WHERE service = ?1",
    ] {
        tx.execute(sql, [origin.as_str()])?;
    }
    announce(tx)
}

/// An album about which something is missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenAlbum {
    pub identity: i64,
    /// The MusicBrainz id of the release, from tags or a server.
    pub mbid: Option<String>,
    pub title: String,
    pub artist: String,
    pub tracks: u32,
    pub year: Option<i32>,
}

impl OpenAlbum {
    /// Under which [`note_lookup`] keeps how the search went.
    pub fn lookup_key(&self) -> String {
        format!("album:{}", self.identity)
    }
}

/// Albums without a first year, a genre or a cover that MusicBrainz was not asked about, the newest in the library
/// first.
pub fn albums_to_look_up(
    conn: &Connection,
    now_ms: i64,
    limit: u32,
) -> Result<Vec<OpenAlbum>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT a.identity_id, i.mbid, a.title, a.artist_text,
           (SELECT count(*) FROM track t WHERE t.album_id = a.id), coalesce(a.original_year, a.year)
         FROM album a JOIN identity i ON i.id = a.identity_id JOIN source s ON s.id = a.source_id
         LEFT JOIN lookup l ON l.service = 'musicbrainz' AND l.request_key = 'album:' || a.identity_id
         WHERE s.enabled = 1 AND (l.service IS NULL OR l.next_try_ms <= ?1)
           AND (a.original_year IS NULL OR a.artwork_id IS NULL OR NOT EXISTS (
             SELECT 1 FROM track t JOIN track_genre g ON g.track_id = t.id WHERE t.album_id = a.id))
         GROUP BY a.identity_id ORDER BY max(a.added_ms) DESC, a.identity_id DESC LIMIT ?2",
    )?;
    let rows = query.query_map(params![now_ms, limit], |row| {
        Ok(OpenAlbum {
            identity: row.get(0)?,
            mbid: row.get(1)?,
            title: row.get(2)?,
            artist: row.get(3)?,
            tracks: row.get(4)?,
            year: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// An album without a cover, and the ids under which the archive can have one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverless {
    pub identity: i64,
    pub release: Option<String>,
    pub release_group: Option<String>,
}

impl Coverless {
    pub fn lookup_key(&self) -> String {
        format!("album:{}", self.identity)
    }
}

pub fn albums_without_cover(
    conn: &Connection,
    now_ms: i64,
    limit: u32,
) -> Result<Vec<Coverless>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT a.identity_id, i.mbid, g.value_json ->> '$'
         FROM album a JOIN identity i ON i.id = a.identity_id JOIN source s ON s.id = a.source_id
         LEFT JOIN fact g ON g.identity_id = a.identity_id AND g.field = 'release_group'
         LEFT JOIN lookup l ON l.service = 'coverartarchive' AND l.request_key = 'album:' || a.identity_id
         WHERE s.enabled = 1 AND a.artwork_id IS NULL AND (l.service IS NULL OR l.next_try_ms <= ?1)
           AND (i.mbid IS NOT NULL OR g.value_json IS NOT NULL)
         GROUP BY a.identity_id ORDER BY max(a.added_ms) DESC, a.identity_id DESC LIMIT ?2",
    )?;
    let rows = query.query_map(params![now_ms, limit], |row| {
        Ok(Coverless {
            identity: row.get(0)?,
            release: row.get(1)?,
            release_group: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// How a search ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookup {
    Found,
    Nothing,
    /// Something was found that may be another thing.
    Unsure,
    Failed,
}

impl Lookup {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Found => "found",
            Self::Nothing => "nothing",
            Self::Unsure => "unsure",
            Self::Failed => "failed",
        }
    }
}

/// Notes that a service was asked, so that it is not asked again before `next_try_ms`, or never.
pub fn note_lookup(
    tx: &WriteTx<'_>,
    service: Origin,
    key: &str,
    lookup: Lookup,
    next_try_ms: Option<i64>,
) -> Result<(), DbError> {
    tx.prepare_cached(
        "INSERT INTO lookup(service, request_key, state, tries, next_try_ms) VALUES (?1, ?2, ?3, 1, ?4)
         ON CONFLICT(service, request_key) DO UPDATE SET state = excluded.state, tries = tries + 1,
           next_try_ms = excluded.next_try_ms",
    )?
    .execute(params![service.as_str(), key, lookup.as_str(), next_try_ms])?;
    Ok(())
}

/// Whether the service may be asked this now.
pub fn is_due(conn: &Connection, service: Origin, key: &str, now_ms: i64) -> Result<bool, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT NOT EXISTS (SELECT 1 FROM lookup WHERE service = ?1 AND request_key = ?2
           AND (next_try_ms IS NULL OR next_try_ms > ?3))",
    )?;
    Ok(query.query_row(params![service.as_str(), key, now_ms], |row| row.get(0))?)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlbumArtist {
    pub identity: i64,
    pub mbid: Option<String>,
    pub name: String,
}

pub fn artists_of_album(conn: &Connection, album: i64) -> Result<Vec<AlbumArtist>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT DISTINCT r.identity_id, i.mbid, r.name FROM album a
         JOIN album_artist x ON x.album_id = a.id JOIN artist r ON r.id = x.artist_id
         JOIN identity i ON i.id = r.identity_id WHERE a.identity_id = ?1",
    )?;
    let rows = query.query_map([album], |row| {
        Ok(AlbumArtist {
            identity: row.get(0)?,
            mbid: row.get(1)?,
            name: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn put_lyrics(
    tx: &WriteTx<'_>,
    track: i64,
    origin: Origin,
    synced: bool,
    body: &str,
    now_ms: i64,
) -> Result<(), DbError> {
    tx.prepare_cached(
        "INSERT INTO lyrics(identity_id, origin, synced, body, fetched_ms) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(identity_id, origin, lang) DO UPDATE SET synced = excluded.synced,
           body = excluded.body, fetched_ms = excluded.fetched_ms",
    )?
    .execute(params![track, origin.as_str(), synced, body, now_ms])?;
    Ok(())
}

pub fn lyrics(conn: &Connection, track: i64, origin: Origin) -> Result<Option<String>, DbError> {
    let mut query =
        conn.prepare_cached("SELECT body FROM lyrics WHERE identity_id = ?1 AND origin = ?2")?;
    Ok(query
        .query_row(params![track, origin.as_str()], |row| row.get(0))
        .optional()?)
}
