//! Rove's own notion of one recording, release or artist, shared by all sources.
//!
//! Matching goes by MusicBrainz id first. Without one, a normalised key made by the caller must be
//! equal and, for recordings, the length must agree. When in doubt, two identities stay apart: a
//! wrong merge mixes histories, while a missed one can still be merged later.

use rusqlite::{Connection, OptionalExtension, params};

use crate::{DbError, WriteTx};

/// How far apart the lengths of the same recording may be. Encoders and tag rounding account for
/// about a second.
pub const DURATION_TOLERANCE_MS: u64 = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityKind {
    Track,
    Album,
    Artist,
}

impl IdentityKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Artist => "artist",
        }
    }
}

/// What is known about an item when looking for its identity.
#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub kind: IdentityKind,
    pub mbid: Option<&'a str>,
    /// Normalised title and artist. An empty key matches nothing.
    pub match_key: &'a str,
    /// Zero when unknown. A track of unknown length is never matched by key.
    pub duration_ms: u64,
}

/// Returns the identity for an item, and makes one if none fits.
///
/// An identity found by key takes over the MusicBrainz id if it had none. Merged identities lead to
/// the one they were merged into.
pub fn find_or_create(tx: &WriteTx<'_>, wanted: &Candidate<'_>) -> Result<i64, DbError> {
    if let Some(mbid) = wanted.mbid
        && let Some(id) = by_mbid(tx, wanted.kind, mbid)?
    {
        return root(tx, id);
    }
    if let Some(id) = by_key(tx, wanted)? {
        adopt_mbid(tx, id, wanted.mbid)?;
        return root(tx, id);
    }
    tx.prepare_cached(
        "INSERT INTO identity(kind, mbid, match_key, duration_ms) VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![
        wanted.kind.as_str(),
        wanted.mbid,
        wanted.match_key,
        duration(wanted)?
    ])?;
    Ok(tx.last_insert_rowid())
}

/// Decides whether an item that already has an identity keeps it after a change at the source.
///
/// It does unless the facts now contradict it. A corrected title therefore keeps its history, while
/// a file replaced by another recording does not.
pub(super) fn keep_or_replace(
    tx: &WriteTx<'_>,
    current: i64,
    wanted: &Candidate<'_>,
) -> Result<i64, DbError> {
    let current = root(tx, current)?;
    let (mbid, known_ms): (Option<String>, Option<i64>) = tx
        .prepare_cached("SELECT mbid, duration_ms FROM identity WHERE id = ?1")?
        .query_row([current], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let same_length = match (known_ms, duration(wanted)?) {
        (Some(a), Some(b)) => a.abs_diff(b) <= DURATION_TOLERANCE_MS,
        _ => true,
    };
    let keep = match (mbid.as_deref(), wanted.mbid) {
        (Some(a), Some(b)) => a == b,
        (None, Some(b)) => same_length && by_mbid(tx, wanted.kind, b)?.is_none(),
        (_, None) => same_length,
    };
    if !keep {
        return find_or_create(tx, wanted);
    }
    adopt_mbid(tx, current, wanted.mbid)?;
    // Follow a corrected title, but only while no other source relies on the old key.
    let table = wanted.kind.as_str();
    tx.prepare_cached(&format!(
        "UPDATE identity SET match_key = ?2, duration_ms = coalesce(duration_ms, ?3)
         WHERE id = ?1 AND (match_key <> ?2 OR duration_ms IS NULL)
           AND (SELECT count(*) FROM {table} WHERE identity_id = ?1) = 1"
    ))?
    .execute(params![current, wanted.match_key, duration(wanted)?])?;
    Ok(current)
}

/// Follows merges to the identity that stands for this one now.
pub fn root(conn: &Connection, id: i64) -> Result<i64, DbError> {
    // UNION, not UNION ALL, so that a damaged file with a loop cannot hang.
    conn.prepare_cached(
        "WITH RECURSIVE chain(id) AS (
           SELECT ?1 UNION
           SELECT i.merged_into FROM identity i JOIN chain c ON i.id = c.id
           WHERE i.merged_into IS NOT NULL)
         SELECT i.id FROM chain c JOIN identity i ON i.id = c.id WHERE i.merged_into IS NULL",
    )?
    .query_row([id], |row| row.get(0))
    .optional()?
    .ok_or(DbError::NotFound("identity"))
}

fn by_mbid(conn: &Connection, kind: IdentityKind, mbid: &str) -> Result<Option<i64>, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT id FROM identity WHERE kind = ?1 AND mbid = ?2
         ORDER BY merged_into IS NOT NULL, id LIMIT 1",
    )?;
    Ok(query
        .query_row([kind.as_str(), mbid], |row| row.get(0))
        .optional()?)
}

fn by_key(conn: &Connection, wanted: &Candidate<'_>) -> Result<Option<i64>, DbError> {
    if wanted.match_key.is_empty() {
        return Ok(None);
    }
    let length = duration(wanted)?;
    if wanted.kind == IdentityKind::Track && length.is_none() {
        return Ok(None);
    }
    // An identity with another MusicBrainz id is a different thing by definition.
    let mut query = conn.prepare_cached(
        "SELECT id FROM identity
         WHERE kind = ?1 AND match_key = ?2 AND (mbid IS NULL OR ?3 IS NULL OR mbid = ?3)
           AND (kind <> 'track' OR abs(duration_ms - ?4) <= ?5)
         ORDER BY merged_into IS NOT NULL, abs(duration_ms - ?4), id LIMIT 1",
    )?;
    let tolerance = super::to_i64(DURATION_TOLERANCE_MS, "tolerance")?;
    let found = query
        .query_row(
            params![
                wanted.kind.as_str(),
                wanted.match_key,
                wanted.mbid,
                length,
                tolerance
            ],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found)
}

fn adopt_mbid(tx: &WriteTx<'_>, id: i64, mbid: Option<&str>) -> Result<(), DbError> {
    if let Some(mbid) = mbid {
        tx.prepare_cached("UPDATE identity SET mbid = ?2 WHERE id = ?1 AND mbid IS NULL")?
            .execute(params![id, mbid])?;
    }
    Ok(())
}

fn duration(wanted: &Candidate<'_>) -> Result<Option<i64>, DbError> {
    match wanted.duration_ms {
        0 => Ok(None),
        ms => super::to_i64(ms, "duration").map(Some),
    }
}
