//! Storing what a source reports about its library.
//!
//! Every write belongs to a batch, which stamps rows with the sync generation, keeps the search
//! index in step, and refreshes album progress once at the end.

use std::collections::BTreeSet;

use rove_types::{
    Album, Artist, ArtistCredit, ArtworkRef, CreditRole, ItemKey, ItemKind, SourceId, Track,
};
use rusqlite::{Connection, OptionalExtension, ToSql, params};

use super::identity::{self, Candidate, IdentityKind};
use super::text::{clean_mbid, genre_key, sort_text};
use super::{revision, sources, stats, to_i64};
use crate::{DbError, WriteTx, search};

/// Runs `work` as one batch for one source.
///
/// Store artists before the albums and tracks that name them, and albums before their tracks. A
/// reference to something not stored yet is left empty until the item is stored again.
pub fn batch<T>(
    tx: &WriteTx<'_>,
    source: &SourceId,
    generation: i64,
    work: impl FnOnce(&mut Batch<'_>) -> Result<T, DbError>,
) -> Result<T, DbError> {
    let source_row = sources::row_id(tx, source)?;
    let mut batch = Batch {
        tx,
        source,
        source_row,
        generation,
        albums: BTreeSet::new(),
        touched: BTreeSet::new(),
        keep_marks: false,
    };
    let result = work(&mut batch)?;
    for album in batch.albums {
        stats::refresh_album(tx, album)?;
    }
    revision::bump(tx, &batch.touched)?;
    Ok(result)
}

/// An open batch. See [`batch`].
///
/// `match_key` is the caller's normalised form of title and artist, used to recognise the same
/// recording, release or artist on another source. An empty key matches nothing.
pub struct Batch<'a> {
    tx: &'a WriteTx<'a>,
    source: &'a SourceId,
    source_row: i64,
    generation: i64,
    /// Albums whose progress may have changed.
    albums: BTreeSet<i64>,
    /// Kinds whose lists may have changed.
    touched: BTreeSet<ItemKind>,
    keep_marks: bool,
}

impl Batch<'_> {
    /// For a source that knows nothing of favourites and ratings: those of stored items stay.
    pub fn keep_marks(&mut self) {
        self.keep_marks = true;
    }

    /// Adds or updates an artist and returns its row id.
    pub fn artist(&mut self, artist: &Artist, match_key: &str) -> Result<i64, DbError> {
        self.check(&artist.key, ItemKind::Artist)?;
        let old: Option<(i64, String)> = self
            .tx
            .prepare_cached(
                "SELECT identity_id, name FROM artist WHERE source_id = ?1 AND remote_id = ?2",
            )?
            .query_row(params![self.source_row, &*artist.key.remote_id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        let mbid = clean_mbid(artist.artist_mbid.as_deref());
        let wanted = Candidate {
            kind: IdentityKind::Artist,
            mbid: mbid.as_deref(),
            match_key,
            duration_ms: 0,
        };
        let identity = self.identity(old.as_ref().map(|old| old.0), &wanted)?;
        let artwork = self.artwork(artist.artwork.as_ref())?;
        let id = self
            .tx
            .prepare_cached(
                "INSERT INTO artist(source_id, remote_id, identity_id, name, sort_name, artwork_id,
                   starred_ms, rating, generation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(source_id, remote_id) DO UPDATE SET
                   identity_id = excluded.identity_id, name = excluded.name,
                   sort_name = excluded.sort_name, artwork_id = excluded.artwork_id,
                   starred_ms = iif(?10, artist.starred_ms, excluded.starred_ms), rating = iif(?10, artist.rating, excluded.rating),
                   generation = excluded.generation
                 RETURNING id",
            )?
            .query_row(
                params![
                    self.source_row,
                    &*artist.key.remote_id,
                    identity,
                    artist.name,
                    sort_text(artist.sort_name.as_deref(), &artist.name),
                    artwork,
                    artist.starred_ms,
                    artist.rating.map(|rating| rating.stars()),
                    self.generation,
                    self.keep_marks
                ],
                |row| row.get(0),
            )?;
        if old.is_none_or(|old| old.1 != artist.name) {
            search::index(self.tx, ItemKind::Artist, id, &artist.name, "", "")?;
        }
        Ok(id)
    }

    /// Adds or updates an album and returns its row id.
    pub fn album(&mut self, album: &Album, match_key: &str) -> Result<i64, DbError> {
        self.check(&album.key, ItemKind::Album)?;
        let old: Option<(i64, String, String)> = self
            .tx
            .prepare_cached(
                "SELECT identity_id, title, artist_text FROM album
                 WHERE source_id = ?1 AND remote_id = ?2",
            )?
            .query_row(params![self.source_row, &*album.key.remote_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?;
        let mbid = clean_mbid(album.release_mbid.as_deref());
        let wanted = Candidate {
            kind: IdentityKind::Album,
            mbid: mbid.as_deref(),
            match_key,
            duration_ms: 0,
        };
        let identity = self.identity(old.as_ref().map(|old| old.0), &wanted)?;
        let artwork = self.artwork(album.artwork.as_ref())?;
        let id = self
            .tx
            .prepare_cached(
                "INSERT INTO album(source_id, remote_id, identity_id, title, sort_title, artist_text,
                   year, original_year, release_type, compilation, label, track_total, artwork_id,
                   added_ms, starred_ms, rating, generation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                 ON CONFLICT(source_id, remote_id) DO UPDATE SET
                   identity_id = excluded.identity_id, title = excluded.title,
                   sort_title = excluded.sort_title, artist_text = excluded.artist_text,
                   year = excluded.year, original_year = excluded.original_year,
                   release_type = excluded.release_type, compilation = excluded.compilation,
                   label = excluded.label, track_total = excluded.track_total,
                   artwork_id = excluded.artwork_id, added_ms = excluded.added_ms,
                   starred_ms = iif(?18, album.starred_ms, excluded.starred_ms), rating = iif(?18, album.rating, excluded.rating),
                   generation = excluded.generation
                 RETURNING id",
            )?
            .query_row(
                params![
                    self.source_row,
                    &*album.key.remote_id,
                    identity,
                    album.title,
                    sort_text(album.sort_title.as_deref(), &album.title),
                    album.artist_text,
                    album.year,
                    album.original_year,
                    album.release_type,
                    album.compilation,
                    album.label,
                    album.track_total,
                    artwork,
                    album.added_ms,
                    album.starred_ms,
                    album.rating.map(|rating| rating.stars()),
                    self.generation,
                    self.keep_marks
                ],
                |row| row.get(0),
            )?;
        self.tx
            .prepare_cached("DELETE FROM album_artist WHERE album_id = ?1")?
            .execute([id])?;
        for (position, artist, _) in self
            .credited(&album.credits)?
            .into_iter()
            .filter(|credit| credit.2 == CreditRole::Main)
        {
            self.tx
                .prepare_cached(
                    "INSERT INTO album_artist(album_id, artist_id, position) VALUES (?1, ?2, ?3)",
                )?
                .execute(params![id, artist, position])?;
        }
        let title_changed = old.as_ref().is_some_and(|old| old.1 != album.title);
        if old.is_none_or(|old| old.1 != album.title || old.2 != album.artist_text) {
            search::index(
                self.tx,
                ItemKind::Album,
                id,
                &album.title,
                &album.artist_text,
                "",
            )?;
        }
        if title_changed {
            search::index_tracks_of(self.tx, id, &album.title)?;
        }
        self.albums.insert(id);
        Ok(id)
    }

    /// Adds or updates a track and returns its row id.
    pub fn track(&mut self, track: &Track, match_key: &str) -> Result<i64, DbError> {
        self.check(&track.key, ItemKind::Track)?;
        let duration_ms = to_i64(track.duration_ms, "track duration")?;
        let old: Option<(i64, Option<i64>, [String; 3])> = self
            .tx
            .prepare_cached(
                "SELECT t.identity_id, t.album_id, t.title, t.artist_text, coalesce(a.title, '')
                 FROM track t LEFT JOIN album a ON a.id = t.album_id
                 WHERE t.source_id = ?1 AND t.remote_id = ?2",
            )?
            .query_row(params![self.source_row, &*track.key.remote_id], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    [row.get(2)?, row.get(3)?, row.get(4)?],
                ))
            })
            .optional()?;
        let mbid = clean_mbid(track.recording_mbid.as_deref());
        let wanted = Candidate {
            kind: IdentityKind::Track,
            mbid: mbid.as_deref(),
            match_key,
            duration_ms: track.duration_ms,
        };
        let identity = self.identity(old.as_ref().map(|old| old.0), &wanted)?;
        let album: Option<(i64, String)> = match &track.album {
            Some(album) => self.stored_album(&album.key)?,
            None => None,
        };
        let album_id = album.as_ref().map(|album| album.0);
        let format = &track.format;
        let size = format
            .size_bytes
            .map(|size| to_i64(size, "file size"))
            .transpose()?;
        let id = self
            .tx
            .prepare_cached(
                "INSERT INTO track(source_id, remote_id, identity_id, album_id, title, sort_title,
                   artist_text, disc, number, duration_ms, year, codec, bitrate, sample_rate,
                   bit_depth, channels, size, bpm, rg_track_gain, rg_track_peak, rg_album_gain,
                   rg_album_peak, path, mtime_ms, added_ms, starred_ms, rating, generation)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                   ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28)
                 ON CONFLICT(source_id, remote_id) DO UPDATE SET
                   identity_id = excluded.identity_id, album_id = excluded.album_id,
                   title = excluded.title, sort_title = excluded.sort_title,
                   artist_text = excluded.artist_text, disc = excluded.disc,
                   number = excluded.number, duration_ms = excluded.duration_ms,
                   year = excluded.year, codec = excluded.codec, bitrate = excluded.bitrate,
                   sample_rate = excluded.sample_rate, bit_depth = excluded.bit_depth,
                   channels = excluded.channels, size = excluded.size, bpm = excluded.bpm,
                   rg_track_gain = excluded.rg_track_gain, rg_track_peak = excluded.rg_track_peak,
                   rg_album_gain = excluded.rg_album_gain, rg_album_peak = excluded.rg_album_peak,
                   path = excluded.path, mtime_ms = excluded.mtime_ms,
                   added_ms = excluded.added_ms, starred_ms = iif(?29, track.starred_ms, excluded.starred_ms),
                   rating = iif(?29, track.rating, excluded.rating), generation = excluded.generation
                 RETURNING id",
            )?
            .query_row(
                params![
                    self.source_row,
                    &*track.key.remote_id,
                    identity,
                    album_id,
                    track.title,
                    sort_text(track.sort_title.as_deref(), &track.title),
                    track.artist_text,
                    track.disc,
                    track.number,
                    duration_ms,
                    track.year,
                    format.codec,
                    format.bitrate_kbps,
                    format.sample_rate_hz,
                    format.bit_depth,
                    format.channels,
                    size,
                    track.bpm,
                    track.replay_gain.track_gain,
                    track.replay_gain.track_peak,
                    track.replay_gain.album_gain,
                    track.replay_gain.album_peak,
                    track.path,
                    track.modified_ms,
                    track.added_ms,
                    track.starred_ms,
                    track.rating.map(|rating| rating.stars()),
                    self.generation,
                    self.keep_marks
                ],
                |row| row.get(0),
            )?;
        self.track_details(id, track)?;
        let album_title = album.as_ref().map_or("", |album| album.1.as_str());
        let words = [
            track.title.as_str(),
            track.artist_text.as_str(),
            album_title,
        ];
        // Replacing a search entry is slow, and most tracks of a new scan are unchanged.
        if old.as_ref().is_none_or(|old| old.2 != words) {
            search::index(self.tx, ItemKind::Track, id, words[0], words[1], words[2])?;
        }
        self.albums.extend(old.and_then(|old| old.1));
        self.albums.extend(album_id);
        Ok(id)
    }

    /// Removes one item the source says is gone. Returns false if it was not stored.
    pub fn remove(&mut self, key: &ItemKey) -> Result<bool, DbError> {
        self.check(key, key.kind)?;
        let removed = self.delete(key.kind, "remote_id = ?2", &*key.remote_id)?;
        Ok(removed > 0)
    }

    /// For files and folders that could not be read: counts what is stored of them as seen, with their albums and
    /// artists. Call it after storing the items and before [`remove_stale`](Self::remove_stale).
    pub fn keep_unread(&mut self, paths: &[String]) -> Result<(), DbError> {
        let mut keep = self.tx.prepare_cached(
            "UPDATE track SET generation = ?2 WHERE source_id = ?1 AND generation < ?2
               AND (remote_id = ?3 OR substr(remote_id, 1, length(?3) + 1) = ?3 || '/')",
        )?;
        let mut kept = 0;
        for path in paths {
            kept += keep.execute(params![self.source_row, self.generation, path])?;
        }
        if kept == 0 {
            return Ok(());
        }
        for sql in [
            "UPDATE album SET generation = ?2 WHERE source_id = ?1 AND generation < ?2
               AND id IN (SELECT album_id FROM track WHERE source_id = ?1 AND generation = ?2)",
            "UPDATE artist SET generation = ?2 WHERE source_id = ?1 AND generation < ?2
               AND (id IN (SELECT x.artist_id FROM track_artist x JOIN track t ON t.id = x.track_id
                           WHERE t.source_id = ?1 AND t.generation = ?2)
                 OR id IN (SELECT x.artist_id FROM album_artist x JOIN album a ON a.id = x.album_id
                           WHERE a.source_id = ?1 AND a.generation = ?2))",
        ] {
            self.tx
                .prepare_cached(sql)?
                .execute([self.source_row, self.generation])?;
        }
        Ok(())
    }

    /// Removes every item of a kind that the finished full scan did not see, and says how many.
    pub fn remove_stale(&mut self, kind: ItemKind) -> Result<usize, DbError> {
        self.delete(kind, "generation < ?2", self.generation)
    }

    fn delete(
        &mut self,
        kind: ItemKind,
        condition: &'static str,
        value: impl ToSql,
    ) -> Result<usize, DbError> {
        let table = table_of(kind)?;
        self.touched.insert(kind);
        let matching = format!("source_id = ?1 AND {condition}");
        if kind == ItemKind::Track {
            let sql = format!("SELECT DISTINCT album_id FROM track WHERE {matching}");
            for album in self.ids(&sql, &value)? {
                self.albums.extend(album);
            }
        }
        if kind == ItemKind::Album {
            // Tracks that stay must no longer be found by the title of a removed album.
            let sql = format!("SELECT id FROM album WHERE {matching}");
            for album in self.ids(&sql, &value)?.into_iter().flatten() {
                search::index_tracks_of(self.tx, album, "")?;
            }
        }
        let refs =
            format!("kind = '{table}' AND entity_id IN (SELECT id FROM {table} WHERE {matching})");
        for sql in [
            format!(
                "DELETE FROM search WHERE rowid IN (SELECT rowid FROM search_ref WHERE {refs})"
            ),
            format!("DELETE FROM search_ref WHERE {refs}"),
        ] {
            self.tx
                .prepare_cached(&sql)?
                .execute(params![self.source_row, value])?;
        }
        let mut delete = self
            .tx
            .prepare_cached(&format!("DELETE FROM {table} WHERE {matching}"))?;
        Ok(delete.execute(params![self.source_row, value])?)
    }

    fn ids(&self, sql: &str, value: &dyn ToSql) -> Result<Vec<Option<i64>>, DbError> {
        let mut query = self.tx.prepare_cached(sql)?;
        let ids = query.query_map(params![self.source_row, value], |row| row.get(0))?;
        Ok(ids.collect::<Result<_, _>>()?)
    }

    fn check(&mut self, key: &ItemKey, kind: ItemKind) -> Result<(), DbError> {
        if key.source != *self.source || key.kind != kind {
            return Err(DbError::Invalid("item key for this batch"));
        }
        self.touched.insert(kind);
        table_of(kind).map(drop)
    }

    fn identity(&self, old: Option<i64>, wanted: &Candidate<'_>) -> Result<i64, DbError> {
        match old {
            Some(old) => identity::keep_or_replace(self.tx, old, wanted),
            None => identity::find_or_create(self.tx, wanted),
        }
    }

    fn artwork(&self, artwork: Option<&ArtworkRef>) -> Result<Option<i64>, DbError> {
        artwork_row(self.tx, self.source, artwork)
    }

    fn stored_album(&self, key: &ItemKey) -> Result<Option<(i64, String)>, DbError> {
        if key.source != *self.source {
            return Ok(None);
        }
        let mut query = self.tx.prepare_cached(
            "SELECT id, title FROM album WHERE source_id = ?1 AND remote_id = ?2",
        )?;
        let album = query
            .query_row(params![self.source_row, &*key.remote_id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        Ok(album)
    }

    /// The credits whose artist is stored, as (position, artist row, role).
    fn credited(&self, credits: &[ArtistCredit]) -> Result<Vec<(u32, i64, CreditRole)>, DbError> {
        let mut query = self
            .tx
            .prepare_cached("SELECT id FROM artist WHERE source_id = ?1 AND remote_id = ?2")?;
        let mut found = Vec::new();
        for (position, credit) in (0..).zip(credits) {
            let Some(key) = credit.key.as_ref().filter(|key| key.source == *self.source) else {
                continue;
            };
            let artist = query
                .query_row(params![self.source_row, &*key.remote_id], |row| row.get(0))
                .optional()?;
            found.extend(artist.map(|artist| (position, artist, credit.role)));
        }
        Ok(found)
    }

    fn track_details(&self, id: i64, track: &Track) -> Result<(), DbError> {
        for table in ["track_artist", "track_genre", "track_mood"] {
            self.tx
                .prepare_cached(&format!("DELETE FROM {table} WHERE track_id = ?1"))?
                .execute([id])?;
        }
        for (position, artist, role) in self.credited(&track.credits)? {
            self.tx
                .prepare_cached(
                    "INSERT INTO track_artist(track_id, artist_id, role, position)
                     VALUES (?1, ?2, ?3, ?4)",
                )?
                .execute(params![id, artist, role.as_str(), position])?;
        }
        for name in track
            .genres
            .iter()
            .map(|name| name.trim())
            .filter(|name| !name.is_empty())
        {
            let genre: i64 = self
                .tx
                .prepare_cached(
                    "INSERT INTO genre(name, name_key) VALUES (?1, ?2)
                     ON CONFLICT(name_key) DO UPDATE SET name = name RETURNING id",
                )?
                .query_row([name, &genre_key(name)], |row| row.get(0))?;
            self.tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO track_genre(track_id, genre_id) VALUES (?1, ?2)",
                )?
                .execute([id, genre])?;
        }
        for mood in track
            .moods
            .iter()
            .map(|mood| mood.trim())
            .filter(|mood| !mood.is_empty())
        {
            self.tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO track_mood(track_id, mood, origin)
                     VALUES (?1, ?2, 'source')",
                )?
                .execute(params![id, mood.to_lowercase()])?;
        }
        Ok(())
    }
}

/// Whether anything is stored of a source's tracks.
pub fn has_tracks(conn: &Connection, source: &SourceId) -> Result<bool, DbError> {
    let mut query = conn.prepare_cached(
        "SELECT 1 FROM track WHERE source_id = (SELECT id FROM source WHERE uid = ?1)",
    )?;
    Ok(query.exists([source.as_str()])?)
}

pub(super) fn table_of(kind: ItemKind) -> Result<&'static str, DbError> {
    match kind {
        ItemKind::Track | ItemKind::Album | ItemKind::Artist => Ok(kind.as_str()),
        ItemKind::Playlist | ItemKind::Genre => Err(DbError::Invalid("catalogue item kind")),
    }
}

/// The row that names an image of this source, made if there is none.
pub(super) fn artwork_row(
    tx: &WriteTx<'_>,
    source: &SourceId,
    artwork: Option<&ArtworkRef>,
) -> Result<Option<i64>, DbError> {
    let Some(artwork) = artwork.filter(|artwork| artwork.source == *source) else {
        return Ok(None);
    };
    // The empty update makes RETURNING give the id of an existing row too.
    let id = tx
        .prepare_cached(
            "INSERT INTO artwork(origin, origin_ref) VALUES (?1, ?2)
             ON CONFLICT(origin, origin_ref) DO UPDATE SET origin = origin RETURNING id",
        )?
        .query_row(
            params![sources::artwork_origin(source), &*artwork.remote_id],
            |row| row.get(0),
        )?;
    Ok(Some(id))
}
