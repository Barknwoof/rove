//! The listening history.

use rove_types::ItemKey;
use rusqlite::{Connection, OptionalExtension, params};

use super::{settings, stats, to_i64};
use crate::{DbError, WriteTx};

/// The key of the name of this device among the stored settings.
const DEVICE_UID: &str = "history.device";

/// How a play ended. ARCHITECTURE.md section 9 defines the limits; the recorder applies them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Skipped,
    Partial,
}

/// One listen. It repeats titles so that the history stays readable after its source is removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewPlay {
    /// Unique across devices, so the same play is never counted twice.
    pub uid: String,
    pub device_uid: String,
    pub track_identity: i64,
    pub album_identity: Option<i64>,
    pub artist_identity: Option<i64>,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub recording_mbid: Option<String>,
    /// Where it was played from.
    pub key: Option<ItemKey>,
    pub started_ms: i64,
    /// The listener's offset from UTC at that moment. It decides which day the play counts for.
    pub tz_offset_min: i32,
    /// Sound that reached the device, without pauses and seeks.
    pub heard_ms: u64,
    pub duration_ms: u64,
    pub outcome: Outcome,
    pub session_id: i64,
    /// What it was played from, for example an album or a mix.
    pub context: Option<String>,
    /// `rove` for plays Rove saw itself, otherwise the name of the import.
    pub origin: String,
}

/// The end of the history, which tells a recorder whether its next play opens a new session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LastPlay {
    pub session_id: i64,
    pub started_ms: i64,
    pub heard_ms: u64,
}

/// Stores a play and updates all counts in the same transaction.
///
/// Returns false, and changes nothing, if a play with this uid is already stored.
pub fn record(tx: &WriteTx<'_>, play: &NewPlay) -> Result<bool, DbError> {
    let heard_ms = to_i64(play.heard_ms, "heard time")?;
    let inserted = tx
        .prepare_cached(
            "INSERT INTO play(uid, device_uid, track_identity, album_identity, artist_identity,
               title, artist, album, recording_mbid, source_uid, remote_id, started_ms,
               tz_offset_min, heard_ms, duration_ms, completed, skipped, session_id, context, origin)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
               ?19, ?20)
             ON CONFLICT(uid) DO NOTHING",
        )?
        .execute(params![
            play.uid,
            play.device_uid,
            play.track_identity,
            play.album_identity,
            play.artist_identity,
            play.title,
            play.artist,
            play.album,
            play.recording_mbid,
            play.key.as_ref().map(|key| key.source.as_str()),
            play.key.as_ref().map(|key| &*key.remote_id),
            play.started_ms,
            play.tz_offset_min,
            heard_ms,
            to_i64(play.duration_ms, "duration")?,
            play.outcome == Outcome::Completed,
            play.outcome == Outcome::Skipped,
            play.session_id,
            play.context,
            play.origin,
        ])?;
    if inserted == 0 {
        return Ok(false);
    }
    stats::add_play(tx, tx.last_insert_rowid())?;
    if let Some(album) = play.album_identity {
        stats::refresh_albums_of(tx, album)?;
    }
    Ok(true)
}

/// What the catalogue and the identity add to a play of one track.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Credits {
    /// The first main artist, if the track is still in the catalogue and names one.
    pub artist_identity: Option<i64>,
    pub recording_mbid: Option<String>,
}

/// `track_identity` is the one the track had when it was played. If `key` stands for another recording by now, its
/// artist is not used.
pub fn credits(
    conn: &Connection,
    track_identity: i64,
    key: Option<&ItemKey>,
) -> Result<Credits, DbError> {
    let recording_mbid = conn
        .prepare_cached("SELECT mbid FROM identity WHERE id = ?1")?
        .query_row([track_identity], |row| row.get(0))
        .optional()?
        .flatten();
    let artist_identity = match key {
        Some(key) => conn
            .prepare_cached(
                "SELECT r.identity_id FROM track t JOIN source s ON s.id = t.source_id
                   JOIN track_artist c ON c.track_id = t.id AND c.role = 'main'
                   JOIN artist r ON r.id = c.artist_id
                 WHERE s.uid = ?1 AND t.remote_id = ?2 AND t.identity_id = ?3
                 ORDER BY c.position LIMIT 1",
            )?
            .query_row(
                params![key.source.as_str(), &*key.remote_id, track_identity],
                |row| row.get(0),
            )
            .optional()?,
        None => None,
    };
    Ok(Credits {
        artist_identity,
        recording_mbid,
    })
}

/// A new name for a play that no other device will make.
pub fn new_uid(conn: &Connection) -> Result<String, DbError> {
    Ok(conn.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?)
}

/// The name of this device in the history. It is made on first use and says nothing about the device.
pub fn device_uid(tx: &WriteTx<'_>) -> Result<String, DbError> {
    if let Some(uid) = settings::get(tx, DEVICE_UID)? {
        return Ok(uid);
    }
    let uid = new_uid(tx)?;
    settings::set(tx, DEVICE_UID, &uid)?;
    Ok(uid)
}

/// How far the system's local time is from UTC at a moment, daylight saving included.
///
/// SQLite asks the C library, because the standard library has no answer and it is the same on every platform.
pub fn utc_offset_min(conn: &Connection, at_ms: i64) -> Result<i32, DbError> {
    let at_s = at_ms.div_euclid(1000);
    let offset: Option<i32> = conn
        .prepare_cached(
            "SELECT (CAST(strftime('%s', ?1, 'unixepoch', 'localtime') AS INTEGER) - ?1) / 60",
        )?
        .query_row([at_s], |row| row.get(0))?;
    Ok(offset.unwrap_or(0))
}

/// The play this device stored last. Not the one with the latest start, which a wrong clock can put in the future.
pub fn last(conn: &Connection, device_uid: &str) -> Result<Option<LastPlay>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT session_id, started_ms, heard_ms FROM play WHERE device_uid = ?1
         ORDER BY id DESC LIMIT 1",
    )?;
    let last = query.query_row([device_uid], |row| {
        Ok(LastPlay {
            session_id: row.get(0)?,
            started_ms: row.get(1)?,
            heard_ms: row.get::<_, i64>(2)?.unsigned_abs(),
        })
    });
    Ok(last.optional()?)
}
