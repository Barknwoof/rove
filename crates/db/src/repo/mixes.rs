//! What mixes are made from, and the mixes that were made.
//!
//! A mix is a playlist of kind `generated` without a source. So the lists of server playlists never show one, and
//! [`playlists::tracks`](super::playlists::tracks) reads and plays it like any other.

use std::collections::HashMap;

use rove_types::{ArtworkRef, ItemKind, SourceId};
use rusqlite::{Connection, params};

use super::sources::read_id;
use super::{revision, settings};
use crate::{DbError, WriteTx};

/// The most covers that a mix shows.
pub const COVERS: u32 = 4;
const MADE_FROM: &str = "mixes.made_from";

/// How a track was listened to. See [`TrackStat`](super::stats::TrackStat).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub completions: u32,
    pub first_ms: i64,
    pub last_ms: i64,
    pub taste: f64,
    pub taste_ms: i64,
    /// The latest play was a skip.
    pub last_skipped: bool,
}

/// A track of the library, with what matters for choosing it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub id: i64,
    pub identity: i64,
    pub album: Option<i64>,
    /// Identities of everyone credited, main artists first.
    pub artists: Vec<i64>,
    /// How many of `artists` are main artists.
    pub main_artists: usize,
    pub genres: Vec<i64>,
    /// Of the first release, if that is known.
    pub year: Option<i32>,
    pub disc: u32,
    pub number: Option<u32>,
    pub added_ms: Option<i64>,
    pub starred_ms: Option<i64>,
    pub rating: Option<u8>,
    pub album_starred: bool,
    pub heard: Option<Heard>,
}

/// Every track of the enabled sources, in the order of the sources. One recording can be there more than once.
pub fn songs(conn: &Connection) -> Result<Vec<Song>, DbError> {
    let mut artists = credits(conn)?;
    let mut genres = genres_of(conn)?;
    let mut query = conn.prepare_cached(
        "SELECT t.id, t.identity_id, t.album_id, t.disc, t.number, t.added_ms, t.starred_ms, t.rating,
           coalesce(a.original_year, (SELECT CAST(f.value_json AS INTEGER) FROM fact f
             WHERE f.identity_id = a.identity_id AND f.field = 'original_year' LIMIT 1), a.year, t.year),
           a.starred_ms IS NOT NULL, h.completions, h.first_ms, h.last_ms, h.taste, h.taste_ms,
           CASE WHEN h.skips > 0 THEN (SELECT p.skipped FROM play p WHERE p.track_identity = t.identity_id
             ORDER BY p.started_ms DESC, p.id DESC LIMIT 1) ELSE 0 END
         FROM track t JOIN source s ON s.id = t.source_id AND s.enabled = 1
         LEFT JOIN album a ON a.id = t.album_id
         LEFT JOIN track_stat h ON h.track_identity = t.identity_id
         ORDER BY s.sort, s.id, t.id",
    )?;
    let rows = query.query_map([], |row| {
        let id = row.get(0)?;
        let (main_artists, artists) = artists.remove(&id).unwrap_or_default();
        let completions: Option<u32> = row.get(10)?;
        Ok(Song {
            id,
            identity: row.get(1)?,
            album: row.get(2)?,
            artists,
            main_artists,
            genres: genres.remove(&id).unwrap_or_default(),
            year: row.get(8)?,
            disc: row.get(3)?,
            number: row.get(4)?,
            added_ms: row.get(5)?,
            starred_ms: row.get(6)?,
            rating: row.get(7)?,
            album_starred: row.get(9)?,
            heard: match completions {
                Some(completions) => Some(Heard {
                    completions,
                    first_ms: row.get(11)?,
                    last_ms: row.get(12)?,
                    taste: row.get(13)?,
                    taste_ms: row.get(14)?,
                    last_skipped: row.get::<_, Option<bool>>(15)?.unwrap_or(false),
                }),
                None => None,
            },
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// By track: how many are main artists, and all identities.
fn credits(conn: &Connection) -> Result<HashMap<i64, (usize, Vec<i64>)>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT c.track_id, r.identity_id, c.role = 'main' FROM track_artist c JOIN artist r ON r.id = c.artist_id
         ORDER BY c.track_id, c.role <> 'main', c.position",
    )?;
    let mut found: HashMap<i64, (usize, Vec<i64>)> = HashMap::new();
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let (main, artists) = found.entry(row.get(0)?).or_default();
        let artist = row.get(1)?;
        if !artists.contains(&artist) {
            artists.push(artist);
            *main += usize::from(row.get::<_, bool>(2)?);
        }
    }
    Ok(found)
}

/// Its own genres, and those that were found online for its album if the library knows them too.
fn genres_of(conn: &Connection) -> Result<HashMap<i64, Vec<i64>>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT track_id, genre_id FROM track_genre
         UNION
         SELECT t.id, g.id FROM fact f JOIN album a ON a.identity_id = f.identity_id
           JOIN track t ON t.album_id = a.id JOIN json_each(f.value_json) j
           JOIN genre g ON g.name_key = json_extract(j.value, '$.key')
         WHERE f.field = 'genres' AND json_type(f.value_json) = 'array' AND j.type = 'object'
         ORDER BY 1, 2",
    )?;
    let mut found: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        found.entry(row.get(0)?).or_default().push(row.get(1)?);
    }
    Ok(found)
}

pub fn genre_names(conn: &Connection) -> Result<HashMap<i64, String>, DbError> {
    let mut query = conn.prepare_cached("SELECT id, name FROM genre")?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// An artist of an enabled source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub name: String,
    pub starred: bool,
}

/// By identity.
pub fn artist_names(conn: &Connection) -> Result<HashMap<i64, Named>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT r.identity_id, r.name, r.starred_ms IS NOT NULL FROM artist r
         JOIN source s ON s.id = r.source_id AND s.enabled = 1 ORDER BY s.sort, s.id, r.id",
    )?;
    let mut found: HashMap<i64, Named> = HashMap::new();
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let starred = row.get(2)?;
        match found.get_mut(&row.get(0)?) {
            Some(named) => named.starred |= starred,
            None => {
                let name = row.get(1)?;
                found.insert(row.get(0)?, Named { name, starred });
            }
        }
    }
    Ok(found)
}

/// A play that was heard to the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Completion {
    pub session: i64,
    pub identity: i64,
    pub started_ms: i64,
}

pub fn completions_since(conn: &Connection, since_ms: i64) -> Result<Vec<Completion>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT session_id, track_identity, started_ms FROM play
         WHERE started_ms >= ?1 AND completed = 1 ORDER BY started_ms, id",
    )?;
    let rows = query.query_map([since_ms], |row| {
        Ok(Completion {
            session: row.get(0)?,
            identity: row.get(1)?,
            started_ms: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// An album that was started and not finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub album: i64,
    pub done: u32,
    pub of: u32,
}

/// Albums of `at_least` tracks or more that were last played before a moment, the latest first.
pub fn unfinished(
    conn: &Connection,
    before_ms: i64,
    at_least: u32,
) -> Result<Vec<Unfinished>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT p.album_id, p.completed, p.eligible FROM album_progress p
           JOIN album a ON a.id = p.album_id JOIN source s ON s.id = a.source_id AND s.enabled = 1
         WHERE p.eligible >= ?2 AND p.completed > 0 AND p.completed < p.eligible AND p.last_ms < ?1
         ORDER BY p.last_ms DESC, p.album_id",
    )?;
    let rows = query.query_map(params![before_ms, at_least], |row| {
        Ok(Unfinished {
            album: row.get(0)?,
            done: row.get(1)?,
            of: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Something that differs whenever the library or the history does.
pub fn state(conn: &Connection) -> Result<String, DbError> {
    let library = revision::get(conn)?;
    let plays: i64 = conn.query_row("SELECT coalesce(max(id), 0) FROM play", [], |row| {
        row.get(0)
    })?;
    Ok(format!(
        "{} {} {} {plays}",
        library.tracks, library.albums, library.artists
    ))
}

/// What the stored mixes were made from, as [`replace`] was told.
pub fn made_from(conn: &Connection) -> Result<Option<String>, DbError> {
    settings::get(conn, MADE_FROM)
}

/// A mix to be stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMix {
    /// Names the mix for good. The same one tomorrow is another version of this mix.
    pub code: String,
    /// The genre or artist it is about, or nothing.
    pub subject: String,
    /// Ids of tracks, each with the reason it was chosen as JSON.
    pub tracks: Vec<(i64, String)>,
}

/// Makes these the only mixes. One that is as it was is not touched, and if all are, no list moves.
pub fn replace(
    tx: &WriteTx<'_>,
    mixes: &[NewMix],
    made_from: &str,
    now_ms: i64,
) -> Result<(), DbError> {
    settings::set(tx, MADE_FROM, made_from)?;
    let mut old: HashMap<String, (i64, String)> = tx
        .prepare_cached(
            "SELECT uid, id, name FROM playlist WHERE kind = 'generated' AND source_id IS NULL",
        )?
        .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
        .collect::<Result<_, _>>()?;
    let mut changed = false;
    for mix in mixes {
        let uid = uid_of(&mix.code);
        if let Some((id, subject)) = old.remove(&uid)
            && subject == mix.subject
            && stored(tx, id)? == mix.tracks
        {
            continue;
        }
        store(tx, &uid, mix, now_ms)?;
        changed = true;
    }
    for (id, _) in old.values() {
        tx.prepare_cached("DELETE FROM playlist WHERE id = ?1")?
            .execute([id])?;
        changed = true;
    }
    if changed {
        revision::bump(tx, &[ItemKind::Playlist].into())?;
    }
    Ok(())
}

/// Playlists of servers have a space in theirs, so the two never meet.
fn uid_of(code: &str) -> String {
    format!("mix:{code}")
}

fn stored(conn: &Connection, id: i64) -> Result<Vec<(i64, String)>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT coalesce(track_id, 0), coalesce(reason_json, '') FROM playlist_item
         WHERE playlist_id = ?1 ORDER BY position",
    )?;
    let rows = query.query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn store(tx: &WriteTx<'_>, uid: &str, mix: &NewMix, now_ms: i64) -> Result<(), DbError> {
    let id: i64 = tx
        .prepare_cached(
            "INSERT INTO playlist(uid, kind, name, updated_ms, editable) VALUES (?1, 'generated', ?2, ?3, 0)
             ON CONFLICT(uid) DO UPDATE SET name = excluded.name, updated_ms = excluded.updated_ms
             RETURNING id",
        )?
        .query_row(params![uid, mix.subject, now_ms], |row| row.get(0))?;
    tx.prepare_cached("DELETE FROM playlist_item WHERE playlist_id = ?1")?
        .execute([id])?;
    // A track that left the library since the songs were read is left out.
    let mut insert = tx.prepare_cached(
        "INSERT INTO playlist_item(playlist_id, position, identity_id, track_id, title, artist, reason_json)
         SELECT ?1, ?2, identity_id, id, title, artist_text, ?4 FROM track WHERE id = ?3",
    )?;
    for (position, (track, reason)) in (0_i64..).zip(&mix.tracks) {
        insert.execute(params![id, position, track, reason])?;
    }
    Ok(())
}

/// A stored mix. Its id works wherever the id of a playlist does for reading and playing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredMix {
    pub id: i64,
    pub code: String,
    pub subject: String,
    pub updated_ms: i64,
    pub track_count: u32,
    /// Different covers of its first tracks, [`COVERS`] at most.
    pub artwork: Vec<ArtworkRef>,
}

/// In no particular order.
pub fn list(conn: &Connection) -> Result<Vec<StoredMix>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT p.id, substr(p.uid, 5), p.name, p.updated_ms,
           (SELECT count(i.track_id) FROM playlist_item i WHERE i.playlist_id = p.id)
         FROM playlist p WHERE p.kind = 'generated' AND p.source_id IS NULL",
    )?;
    let rows = query.query_map([], |row| {
        Ok(StoredMix {
            id: row.get(0)?,
            code: row.get(1)?,
            subject: row.get(2)?,
            updated_ms: row.get(3)?,
            track_count: row.get(4)?,
            artwork: Vec::new(),
        })
    })?;
    let mut mixes: Vec<StoredMix> = rows.collect::<Result<_, _>>()?;
    for mix in &mut mixes {
        mix.artwork = covers(conn, mix.id)?;
    }
    Ok(mixes)
}

fn covers(conn: &Connection, id: i64) -> Result<Vec<ArtworkRef>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT s.uid, w.origin_ref FROM playlist_item i JOIN track t ON t.id = i.track_id
           JOIN source s ON s.id = t.source_id JOIN album a ON a.id = t.album_id
           JOIN artwork w ON w.id = a.artwork_id AND w.origin = 'source:' || s.uid
         WHERE i.playlist_id = ?1 GROUP BY w.id ORDER BY min(i.position) LIMIT ?2",
    )?;
    let rows = query.query_map(params![id, COVERS], |row| {
        let source: SourceId = read_id(row, 0)?;
        Ok(ArtworkRef {
            source,
            remote_id: row.get::<_, String>(1)?.into(),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Why each track of a mix was chosen, as JSON, in the order of [`playlists::tracks`](super::playlists::tracks).
pub fn reasons(conn: &Connection, id: i64) -> Result<Vec<Option<String>>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT reason_json FROM playlist_item WHERE playlist_id = ?1 AND track_id IS NOT NULL ORDER BY position",
    )?;
    let rows = query.query_map([id], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}
