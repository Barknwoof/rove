//! What tells which artists are close to each other.
//!
//! Most functions read one kind of fact for the whole library or for one artist. `rove-intel` weighs them. An artist is
//! named here by its row, and one artist can have several rows, one for each source.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};

use crate::{DbError, WriteTx};

/// A session is looked for this long after its start.
const LONGEST_SESSION_MS: i64 = 24 * 60 * 60 * 1000;

/// One row of an artist at a source in use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistEntry {
    pub id: i64,
    /// The identity that stands for the artist now, after merges.
    pub identity: i64,
    pub name: String,
    pub starred: bool,
    pub has_cover: bool,
}

/// Every artist of every source in use, by row.
pub fn artists(conn: &Connection) -> Result<Vec<ArtistEntry>, DbError> {
    let merged = merged(conn)?;
    let mut query = conn.prepare_cached(
        "SELECT r.id, r.identity_id, r.name, r.starred_ms IS NOT NULL, r.artwork_id IS NOT NULL
         FROM artist r WHERE r.source_id IN (SELECT id FROM source WHERE enabled = 1) ORDER BY r.id",
    )?;
    let rows = query.query_map([], |row| {
        let identity = row.get(1)?;
        Ok(ArtistEntry {
            id: row.get(0)?,
            identity: merged.get(&identity).copied().unwrap_or(identity),
            name: row.get(2)?,
            starred: row.get(3)?,
            has_cover: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Artist identities that were merged, each with the one that stands for it now.
pub fn merged(conn: &Connection) -> Result<BTreeMap<i64, i64>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT id FROM identity WHERE kind = 'artist' AND merged_into IS NOT NULL",
    )?;
    let ids = query.query_map([], |row| row.get(0))?;
    ids.map(|id| {
        let id = id?;
        Ok((id, super::identity::root(conn, id)?))
    })
    .collect()
}

/// The genres of artists, from the songs that name them as a main artist.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Genres {
    /// Names as shown, by their normalised key.
    pub names: BTreeMap<String, String>,
    /// (artist row, genre key, songs)
    pub counts: Vec<(i64, String, u32)>,
}

/// Tags and servers come first. What was found online counts only for songs, and then for artists, without any genre.
pub fn genres(conn: &Connection) -> Result<Genres, DbError> {
    // Both are in the order of their primary keys, so one pass joins them. That takes a fraction of the time of a join.
    let credits: Vec<(i64, i64)> = conn
        .prepare_cached(
            "SELECT track_id, artist_id FROM track_artist WHERE role = 'main' ORDER BY track_id",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut counts: BTreeMap<(i64, i64), u32> = BTreeMap::new();
    let mut tagged =
        conn.prepare_cached("SELECT track_id, genre_id FROM track_genre ORDER BY track_id")?;
    let mut rows = tagged.query([])?;
    let mut from = 0;
    while let Some(row) = rows.next()? {
        let (track, genre): (i64, i64) = (row.get(0)?, row.get(1)?);
        while credits.get(from).is_some_and(|credit| credit.0 < track) {
            from += 1;
        }
        for (_, artist) in credits[from..]
            .iter()
            .take_while(|credit| credit.0 == track)
        {
            *counts.entry((*artist, genre)).or_default() += 1;
        }
    }
    let mut genres = Genres::default();
    let mut keys: BTreeMap<i64, String> = BTreeMap::new();
    let mut query = conn.prepare_cached("SELECT id, name, name_key FROM genre")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let key: String = row.get(2)?;
        genres.names.insert(key.clone(), row.get(1)?);
        keys.insert(row.get(0)?, key);
    }
    for ((artist, genre), songs) in counts {
        if let Some(key) = keys.get(&genre) {
            genres.counts.push((artist, key.clone(), songs));
        }
    }
    genres.add_online(
        conn,
        "SELECT c.artist_id, g.value ->> 'key', min(g.value ->> 'name'), count(DISTINCT t.id)
         FROM fact f JOIN album a ON a.identity_id = f.identity_id JOIN track t ON t.album_id = a.id
           JOIN track_artist c ON c.track_id = t.id AND c.role = 'main'
           JOIN json_each(CASE WHEN json_valid(f.value_json) THEN f.value_json ELSE '[]' END) g
         WHERE f.field = 'genres' AND g.type = 'object'
           AND NOT EXISTS (SELECT 1 FROM track_genre x WHERE x.track_id = t.id)
         GROUP BY 1, 2",
        &BTreeSet::new(),
    )?;
    let known = genres.counts.iter().map(|count| count.0).collect();
    genres.add_online(
        conn,
        "SELECT r.id, g.value ->> 'key', min(g.value ->> 'name'), 1
         FROM fact f JOIN artist r ON r.identity_id = f.identity_id
           JOIN json_each(CASE WHEN json_valid(f.value_json) THEN f.value_json ELSE '[]' END) g
         WHERE f.field = 'genres' AND g.type = 'object' GROUP BY 1, 2",
        &known,
    )?;
    Ok(genres)
}

impl Genres {
    /// `sql` gives an artist row, a genre's key and name, and a number of songs. Artists in `known` are left out.
    fn add_online(
        &mut self,
        conn: &Connection,
        sql: &str,
        known: &BTreeSet<i64>,
    ) -> Result<(), DbError> {
        let mut query = conn.prepare_cached(sql)?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let (artist, key): (i64, Option<String>) = (row.get(0)?, row.get(1)?);
            let Some(key) = key.filter(|key| !key.is_empty() && !known.contains(&artist)) else {
                continue;
            };
            let name: Option<String> = row.get(2)?;
            self.names
                .entry(key.clone())
                .or_insert_with(|| name.unwrap_or_else(|| key.clone()));
            self.counts.push((artist, key, row.get(3)?));
        }
        Ok(())
    }
}

/// The mean year of the albums of each artist row that has one. Original years come before those of a reissue.
pub fn years(conn: &Connection) -> Result<Vec<(i64, f64)>, DbError> {
    pairs(
        conn,
        "SELECT c.artist_id, avg(coalesce(a.original_year, a.year))
         FROM album_artist c JOIN album a ON a.id = c.album_id
         WHERE coalesce(a.original_year, a.year) > 0 GROUP BY 1",
        &[],
    )
}

/// How many songs name each artist row together with one of `rows`, on the song or as the artist of its album.
pub fn credited_with(conn: &Connection, rows: &[i64]) -> Result<Vec<(i64, u32)>, DbError> {
    pairs(
        conn,
        "WITH mine(id) AS MATERIALIZED (SELECT value FROM json_each(?1)),
         song(id) AS MATERIALIZED (
           SELECT track_id FROM track_artist WHERE artist_id IN (SELECT id FROM mine)
           UNION SELECT t.id FROM album_artist c JOIN track t ON t.album_id = c.album_id
           WHERE c.artist_id IN (SELECT id FROM mine)),
         credit(track, artist) AS (
           SELECT s.id, c.artist_id FROM song s JOIN track_artist c ON c.track_id = s.id
           UNION SELECT s.id, c.artist_id FROM song s JOIN track t ON t.id = s.id
             JOIN album_artist c ON c.album_id = t.album_id)
         SELECT c.artist, count(DISTINCT t.identity_id) FROM credit c JOIN track t ON t.id = c.track
         GROUP BY 1",
        &[&list(rows)],
    )
}

/// In how many of the last `sessions` sessions with one of `rows` each artist was heard too. Skipped songs do not
/// count. Artists are identities as they were stored with the play, perhaps merged since.
pub fn played_with(
    conn: &Connection,
    rows: &[i64],
    sessions: u32,
) -> Result<Vec<(i64, u32)>, DbError> {
    // A session is named after its start, so the index on the time finds its plays.
    pairs(
        conn,
        "WITH song(identity) AS MATERIALIZED (
           SELECT DISTINCT t.identity_id FROM track_artist c JOIN track t ON t.id = c.track_id
           WHERE c.role = 'main' AND c.artist_id IN (SELECT value FROM json_each(?1))),
         session(id) AS MATERIALIZED (
           SELECT DISTINCT p.session_id FROM song s CROSS JOIN play p ON p.track_identity = s.identity
           WHERE p.skipped = 0 ORDER BY 1 DESC LIMIT ?2)
         SELECT p.artist_identity, count(DISTINCT p.session_id) FROM session s
           CROSS JOIN play p ON p.started_ms BETWEEN s.id AND s.id + ?3 AND p.session_id = s.id
         WHERE p.skipped = 0 AND p.artist_identity IS NOT NULL GROUP BY 1",
        &[&list(rows), &sessions, &LONGEST_SESSION_MS],
    )
}

/// On how many playlists made by hand each artist row is together with one of `rows`. Playlists with more than `longest`
/// songs are left out, because they say little.
pub fn listed_with(
    conn: &Connection,
    rows: &[i64],
    longest: u32,
) -> Result<Vec<(i64, u32)>, DbError> {
    pairs(
        conn,
        "WITH list(id) AS MATERIALIZED (
           SELECT p.id FROM playlist p WHERE p.kind = 'manual' AND p.id IN (
             SELECT i.playlist_id FROM track_artist c JOIN playlist_item i ON i.track_id = c.track_id
             WHERE c.role = 'main' AND c.artist_id IN (SELECT value FROM json_each(?1)))
           AND (SELECT count(*) FROM playlist_item i WHERE i.playlist_id = p.id) <= ?2)
         SELECT c.artist_id, count(DISTINCT l.id) FROM list l JOIN playlist_item i ON i.playlist_id = l.id
           JOIN track_artist c ON c.track_id = i.track_id AND c.role = 'main' GROUP BY 1",
        &[&list(rows), &longest],
    )
}

/// That something outside Rove, for example a web service, says two artists are close.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    /// Who says so.
    pub signal: String,
    pub to: i64,
    /// 0 to 1.
    pub score: f64,
}

/// What is known from outside about an artist identity.
pub fn artist_edges(conn: &Connection, from: i64) -> Result<Vec<Edge>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT signal, to_identity, score FROM similar_edge WHERE kind = 'artist' AND from_identity = ?1
         ORDER BY signal, to_identity",
    )?;
    let edges = query.query_map([from], |row| {
        Ok(Edge {
            signal: row.get(0)?,
            to: row.get(1)?,
            score: row.get(2)?,
        })
    })?;
    Ok(edges.collect::<Result<_, _>>()?)
}

/// Replaces everything that `signal` said about an artist identity. Scores go from 0 to 1.
pub fn set_artist_edges(
    tx: &WriteTx<'_>,
    from: i64,
    signal: &str,
    edges: &[(i64, f64)],
    now_ms: i64,
) -> Result<(), DbError> {
    if edges.iter().any(|edge| !(0.0..=1.0).contains(&edge.1)) {
        return Err(DbError::Invalid("similarity score"));
    }
    tx.prepare_cached(
        "DELETE FROM similar_edge WHERE kind = 'artist' AND from_identity = ?1 AND signal = ?2",
    )?
    .execute(params![from, signal])?;
    let mut insert = tx.prepare_cached(
        "INSERT OR REPLACE INTO similar_edge(kind, from_identity, to_identity, signal, score, updated_ms)
         VALUES ('artist', ?1, ?2, ?3, ?4, ?5)",
    )?;
    for (to, score) in edges {
        insert.execute(params![from, to, signal, score, now_ms])?;
    }
    Ok(())
}

/// The counts of one song for one of its main artists.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub artist: i64,
    pub track_identity: i64,
    pub plays: u32,
    pub skips: u32,
    /// As it stood at `taste_ms`.
    pub taste: f64,
    pub taste_ms: i64,
}

/// Every song ever played that is still in the library, in the order of `track_identity`. A song that several sources
/// have is there once for each.
pub fn heard(conn: &Connection) -> Result<Vec<Heard>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT c.artist_id, s.track_identity, s.plays, s.skips, s.taste, s.taste_ms
         FROM track_stat s CROSS JOIN track t ON t.identity_id = s.track_identity
           CROSS JOIN track_artist c ON c.track_id = t.id AND c.role = 'main'
         ORDER BY s.track_identity",
    )?;
    let rows = query.query_map([], |row| {
        Ok(Heard {
            artist: row.get(0)?,
            track_identity: row.get(1)?,
            plays: row.get(2)?,
            skips: row.get(3)?,
            taste: row.get(4)?,
            taste_ms: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// How many favourite songs and albums each artist row has.
pub fn favourites(conn: &Connection) -> Result<Vec<(i64, u32)>, DbError> {
    pairs(
        conn,
        "SELECT artist, count(*) FROM (
           SELECT c.artist_id AS artist FROM track t JOIN track_artist c ON c.track_id = t.id AND c.role = 'main'
           WHERE t.starred_ms IS NOT NULL
           UNION ALL SELECT c.artist_id FROM album a JOIN album_artist c ON c.album_id = a.id
           WHERE a.starred_ms IS NOT NULL)
         GROUP BY 1",
        &[],
    )
}

/// Of the last `plays` plays of an artist's songs since a moment: how many there are, and how many were skipped.
pub fn last_skips(
    conn: &Connection,
    rows: &[i64],
    since_ms: i64,
    plays: u32,
) -> Result<(u32, u32), DbError> {
    let counts = conn
        .prepare_cached(
            "SELECT count(*), coalesce(sum(skipped), 0) FROM (
               SELECT p.skipped FROM play p WHERE p.started_ms >= ?2 AND p.track_identity IN (
                 SELECT t.identity_id FROM track_artist c JOIN track t ON t.id = c.track_id
                 WHERE c.role = 'main' AND c.artist_id IN (SELECT value FROM json_each(?1)))
               ORDER BY p.started_ms DESC, p.id DESC LIMIT ?3)",
        )?
        .query_row(params![list(rows), since_ms, plays], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    Ok(counts.unwrap_or_default())
}

/// Numbers as a JSON array, which is how one parameter carries many.
fn list(rows: &[i64]) -> String {
    let numbers: Vec<String> = rows.iter().map(i64::to_string).collect();
    format!("[{}]", numbers.join(","))
}

fn pairs<T: rusqlite::types::FromSql>(
    conn: &Connection,
    sql: &str,
    values: &[&dyn rusqlite::ToSql],
) -> Result<Vec<(i64, T)>, DbError> {
    let mut query = conn.prepare_cached(sql)?;
    let rows = query.query_map(values, |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}
