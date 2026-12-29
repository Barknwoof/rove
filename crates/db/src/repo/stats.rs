//! Counts derived from the plays. They are caches: [`rebuild`] makes them again from `play`.

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{DbError, WriteTx};

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;
/// After this time a play counts half as much towards taste.
pub const TASTE_HALF_LIFE_MS: i64 = 30 * DAY_MS;
/// Tracks shorter than this do not count towards finishing an album.
pub const ELIGIBLE_TRACK_MS: i64 = 30_000;
/// What a skip adds to taste. A completed play adds 1, a partial one the share that was heard.
const SKIP_TASTE: f64 = -0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackStat {
    /// Every play, whatever its outcome.
    pub plays: u32,
    pub completions: u32,
    pub skips: u32,
    pub heard_ms: i64,
    pub first_ms: i64,
    pub last_ms: i64,
    /// Decayed liking, as it stood at `taste_ms`.
    pub taste: f64,
    pub taste_ms: i64,
}

/// Progress through one album. Counts distinct recordings of eligible length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AlbumProgress {
    pub eligible: u32,
    /// Those with a completed play that was attributed to this album.
    pub completed: u32,
    /// The most that were completed within one session.
    pub best_session: u32,
    pub last_ms: Option<i64>,
}

struct Play {
    track: i64,
    started_ms: i64,
    tz_offset_min: i64,
    heard_ms: i64,
    duration_ms: i64,
    completed: bool,
    skipped: bool,
}

const PLAY: &str = "SELECT track_identity, started_ms, tz_offset_min, heard_ms, duration_ms,
    completed, skipped FROM play";

/// `None` when the track was never played.
pub fn track(conn: &Connection, identity: i64) -> Result<Option<TrackStat>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT plays, completions, skips, heard_ms, first_ms, last_ms, taste, taste_ms
         FROM track_stat WHERE track_identity = ?1",
    )?;
    let stat = query.query_row([identity], |row| {
        Ok(TrackStat {
            plays: row.get(0)?,
            completions: row.get(1)?,
            skips: row.get(2)?,
            heard_ms: row.get(3)?,
            first_ms: row.get(4)?,
            last_ms: row.get(5)?,
            taste: row.get(6)?,
            taste_ms: row.get(7)?,
        })
    });
    Ok(stat.optional()?)
}

/// `None` when no play was attributed to the album.
pub fn album(conn: &Connection, album_id: i64) -> Result<Option<AlbumProgress>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT eligible, completed, best_session, last_ms FROM album_progress WHERE album_id = ?1",
    )?;
    let progress = query.query_row([album_id], |row| {
        Ok(AlbumProgress {
            eligible: row.get(0)?,
            completed: row.get(1)?,
            best_session: row.get(2)?,
            last_ms: row.get(3)?,
        })
    });
    Ok(progress.optional()?)
}

/// Throws all counts away and makes them again from the plays.
pub fn rebuild(tx: &WriteTx<'_>) -> Result<(), DbError> {
    tx.execute_batch("DELETE FROM track_stat; DELETE FROM day_stat; DELETE FROM album_progress;")?;
    // In the order they were recorded, so that rounding comes out the same too.
    let mut plays = tx.prepare(&format!("{PLAY} ORDER BY id"))?;
    for play in plays.query_map([], read_play)? {
        count(tx, &play?)?;
    }
    let mut albums =
        tx.prepare("SELECT id FROM album WHERE identity_id IN (SELECT album_identity FROM play)")?;
    for album in albums.query_map([], |row| row.get(0))? {
        refresh_album(tx, album?)?;
    }
    Ok(())
}

pub(super) fn add_play(tx: &WriteTx<'_>, play_id: i64) -> Result<(), DbError> {
    let play = tx
        .prepare_cached(&format!("{PLAY} WHERE id = ?1"))?
        .query_row([play_id], read_play)?;
    count(tx, &play)
}

/// Refreshes every stored album that stands for this identity, on any source.
pub(super) fn refresh_albums_of(tx: &WriteTx<'_>, identity: i64) -> Result<(), DbError> {
    let mut albums = tx.prepare_cached("SELECT id FROM album WHERE identity_id = ?1")?;
    for album in albums.query_map([identity], |row| row.get(0))? {
        refresh_album(tx, album?)?;
    }
    Ok(())
}

/// Works out one album's progress from its tracks and plays. Does nothing if the album is gone.
pub(super) fn refresh_album(tx: &WriteTx<'_>, album_id: i64) -> Result<(), DbError> {
    let last_ms: Option<i64> = tx
        .prepare_cached(
            "SELECT max(started_ms) FROM play
             WHERE album_identity = (SELECT identity_id FROM album WHERE id = ?1)",
        )?
        .query_row([album_id], |row| row.get(0))?;
    let Some(last_ms) = last_ms else {
        tx.prepare_cached("DELETE FROM album_progress WHERE album_id = ?1")?
            .execute([album_id])?;
        return Ok(());
    };
    tx.prepare_cached(
        "WITH wanted(identity) AS MATERIALIZED (
           SELECT DISTINCT identity_id FROM track WHERE album_id = ?1 AND duration_ms >= ?3),
         finished(identity, session) AS MATERIALIZED (
           SELECT DISTINCT track_identity, session_id FROM play
           WHERE album_identity = (SELECT identity_id FROM album WHERE id = ?1)
             AND completed = 1 AND track_identity IN (SELECT identity FROM wanted))
         INSERT OR REPLACE INTO album_progress(album_id, eligible, completed, best_session, last_ms)
         VALUES (?1, (SELECT count(*) FROM wanted), (SELECT count(DISTINCT identity) FROM finished),
           coalesce((SELECT max(n) FROM (SELECT count(*) AS n FROM finished GROUP BY session)), 0),
           ?2)",
    )?
    .execute(params![album_id, last_ms, ELIGIBLE_TRACK_MS])?;
    Ok(())
}

fn count(tx: &WriteTx<'_>, play: &Play) -> Result<(), DbError> {
    let stat = add(track(tx, play.track)?, play);
    tx.prepare_cached(
        "INSERT OR REPLACE INTO track_stat(track_identity, plays, completions, skips, heard_ms,
           first_ms, last_ms, taste, taste_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?
    .execute(params![
        play.track,
        stat.plays,
        stat.completions,
        stat.skips,
        stat.heard_ms,
        stat.first_ms,
        stat.last_ms,
        stat.taste,
        stat.taste_ms
    ])?;
    // The listener's own calendar day, as days since 1970-01-01.
    let day = play
        .tz_offset_min
        .saturating_mul(MINUTE_MS)
        .saturating_add(play.started_ms)
        .div_euclid(DAY_MS);
    tx.prepare_cached(
        "INSERT INTO day_stat(day, track_identity, plays, heard_ms) VALUES (?1, ?2, 1, ?3)
         ON CONFLICT(day, track_identity) DO UPDATE SET
           plays = plays + 1, heard_ms = heard_ms + excluded.heard_ms",
    )?
    .execute([day, play.track, play.heard_ms])?;
    Ok(())
}

/// Plays may arrive out of order, for example from an import, so taste is kept as of the latest one.
fn add(old: Option<TrackStat>, play: &Play) -> TrackStat {
    let old = old.unwrap_or(TrackStat {
        plays: 0,
        completions: 0,
        skips: 0,
        heard_ms: 0,
        first_ms: play.started_ms,
        last_ms: play.started_ms,
        taste: 0.0,
        taste_ms: play.started_ms,
    });
    let taste_ms = old.taste_ms.max(play.started_ms);
    TrackStat {
        plays: old.plays.saturating_add(1),
        completions: old.completions.saturating_add(play.completed.into()),
        skips: old.skips.saturating_add(play.skipped.into()),
        heard_ms: old.heard_ms.saturating_add(play.heard_ms),
        first_ms: old.first_ms.min(play.started_ms),
        last_ms: old.last_ms.max(play.started_ms),
        taste: old.taste * decay(old.taste_ms, taste_ms)
            + weight(play) * decay(play.started_ms, taste_ms),
        taste_ms,
    }
}

fn weight(play: &Play) -> f64 {
    if play.completed {
        1.0
    } else if play.skipped {
        SKIP_TASTE
    } else if play.duration_ms > 0 {
        (play.heard_ms as f64 / play.duration_ms as f64).min(1.0)
    } else {
        0.0
    }
}

fn decay(from_ms: i64, to_ms: i64) -> f64 {
    0.5_f64.powf(to_ms.saturating_sub(from_ms) as f64 / TASTE_HALF_LIFE_MS as f64)
}

fn read_play(row: &Row<'_>) -> Result<Play, rusqlite::Error> {
    Ok(Play {
        track: row.get(0)?,
        started_ms: row.get(1)?,
        tz_offset_min: row.get(2)?,
        heard_ms: row.get(3)?,
        duration_ms: row.get(4)?,
        completed: row.get(5)?,
        skipped: row.get(6)?,
    })
}
