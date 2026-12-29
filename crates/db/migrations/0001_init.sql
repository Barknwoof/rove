-- Schema version 1. See docs/ARCHITECTURE.md section 8.
-- The migration runner opens the transaction and sets user_version. Never edit this file after a release.
CREATE TABLE setting(key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE source(id INTEGER PRIMARY KEY, uid TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, name TEXT NOT NULL,
  config_json TEXT NOT NULL DEFAULT '{}', credential_ref TEXT, -- a keystore handle, never the secret
  enabled INTEGER NOT NULL DEFAULT 1, sort INTEGER NOT NULL DEFAULT 0) STRICT;
CREATE TABLE source_capability(source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE,
  name TEXT NOT NULL, versions TEXT NOT NULL, checked_ms INTEGER NOT NULL, PRIMARY KEY(source_id, name)) STRICT, WITHOUT ROWID;
CREATE TABLE sync_state(source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, scope TEXT NOT NULL,
  cursor TEXT, generation INTEGER NOT NULL DEFAULT 0, finished_ms INTEGER, last_error TEXT, PRIMARY KEY(source_id, scope)) STRICT, WITHOUT ROWID;
CREATE TABLE identity(id INTEGER PRIMARY KEY, kind TEXT NOT NULL CHECK(kind IN ('track','album','artist')),
  mbid TEXT, match_key TEXT NOT NULL, duration_ms INTEGER, -- tracks only: the reference length for matching
  merged_into INTEGER REFERENCES identity(id)) STRICT;
CREATE UNIQUE INDEX identity_mbid ON identity(kind, mbid) WHERE mbid IS NOT NULL AND merged_into IS NULL;
CREATE INDEX identity_match ON identity(kind, match_key);
CREATE TABLE artwork(id INTEGER PRIMARY KEY, origin TEXT NOT NULL, origin_ref TEXT NOT NULL, sha256 TEXT,
  width INTEGER, height INTEGER, accent_rgb INTEGER, fetched_ms INTEGER, UNIQUE(origin, origin_ref)) STRICT;
CREATE TABLE artist(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, remote_id TEXT NOT NULL,
  identity_id INTEGER NOT NULL REFERENCES identity(id), name TEXT NOT NULL, sort_name TEXT NOT NULL,
  artwork_id INTEGER REFERENCES artwork(id) ON DELETE SET NULL, starred_ms INTEGER, rating INTEGER, generation INTEGER NOT NULL,
  UNIQUE(source_id, remote_id)) STRICT;
CREATE TABLE album(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, remote_id TEXT NOT NULL,
  identity_id INTEGER NOT NULL REFERENCES identity(id), title TEXT NOT NULL, sort_title TEXT NOT NULL, artist_text TEXT NOT NULL,
  year INTEGER, original_year INTEGER, release_type TEXT, compilation INTEGER NOT NULL DEFAULT 0, label TEXT, track_total INTEGER,
  artwork_id INTEGER REFERENCES artwork(id) ON DELETE SET NULL, added_ms INTEGER, starred_ms INTEGER, rating INTEGER,
  generation INTEGER NOT NULL, UNIQUE(source_id, remote_id)) STRICT;
CREATE TABLE track(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, remote_id TEXT NOT NULL,
  identity_id INTEGER NOT NULL REFERENCES identity(id), album_id INTEGER REFERENCES album(id) ON DELETE SET NULL,
  title TEXT NOT NULL, sort_title TEXT NOT NULL, artist_text TEXT NOT NULL, disc INTEGER NOT NULL DEFAULT 1, number INTEGER,
  duration_ms INTEGER NOT NULL, year INTEGER, codec TEXT, bitrate INTEGER, sample_rate INTEGER, bit_depth INTEGER, channels INTEGER,
  size INTEGER, bpm INTEGER, rg_track_gain REAL, rg_track_peak REAL, rg_album_gain REAL, rg_album_peak REAL,
  path TEXT, mtime_ms INTEGER, added_ms INTEGER, starred_ms INTEGER, rating INTEGER, generation INTEGER NOT NULL,
  UNIQUE(source_id, remote_id)) STRICT;
CREATE INDEX track_album ON track(album_id, disc, number); CREATE INDEX track_identity ON track(identity_id);
CREATE INDEX track_added ON track(added_ms, id, source_id); CREATE INDEX track_sort ON track(sort_title, id, source_id);
CREATE INDEX album_identity ON album(identity_id); CREATE INDEX artist_identity ON artist(identity_id);
CREATE TABLE genre(id INTEGER PRIMARY KEY, name TEXT NOT NULL, name_key TEXT NOT NULL UNIQUE) STRICT;
CREATE TABLE track_genre(track_id INTEGER NOT NULL REFERENCES track(id) ON DELETE CASCADE, genre_id INTEGER NOT NULL REFERENCES genre(id),
  PRIMARY KEY(track_id, genre_id)) STRICT, WITHOUT ROWID;
CREATE INDEX track_genre_by ON track_genre(genre_id, track_id);
CREATE TABLE track_mood(track_id INTEGER NOT NULL REFERENCES track(id) ON DELETE CASCADE, mood TEXT NOT NULL, origin TEXT NOT NULL,
  PRIMARY KEY(track_id, mood, origin)) STRICT, WITHOUT ROWID;
CREATE TABLE track_artist(track_id INTEGER NOT NULL REFERENCES track(id) ON DELETE CASCADE, artist_id INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
  role TEXT NOT NULL, position INTEGER NOT NULL, PRIMARY KEY(track_id, role, position)) STRICT, WITHOUT ROWID;
CREATE INDEX track_artist_by ON track_artist(artist_id, track_id);
CREATE TABLE album_artist(album_id INTEGER NOT NULL REFERENCES album(id) ON DELETE CASCADE, artist_id INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
  position INTEGER NOT NULL, PRIMARY KEY(album_id, position)) STRICT, WITHOUT ROWID;
CREATE TABLE play(id INTEGER PRIMARY KEY, uid TEXT NOT NULL UNIQUE, device_uid TEXT NOT NULL, -- uid allows a later merge between devices
  track_identity INTEGER NOT NULL REFERENCES identity(id), album_identity INTEGER REFERENCES identity(id), artist_identity INTEGER REFERENCES identity(id),
  title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT, recording_mbid TEXT, source_uid TEXT, remote_id TEXT, -- kept if the library goes
  started_ms INTEGER NOT NULL, tz_offset_min INTEGER NOT NULL, heard_ms INTEGER NOT NULL CHECK(heard_ms >= 0), duration_ms INTEGER NOT NULL,
  completed INTEGER NOT NULL, skipped INTEGER NOT NULL, session_id INTEGER NOT NULL, context TEXT, origin TEXT NOT NULL DEFAULT 'rove',
  CHECK(completed IN (0,1) AND skipped IN (0,1) AND completed + skipped < 2)) STRICT;
CREATE INDEX play_time ON play(started_ms); CREATE INDEX play_track ON play(track_identity, started_ms);
CREATE INDEX play_album ON play(album_identity, session_id);
CREATE TABLE track_stat(track_identity INTEGER PRIMARY KEY REFERENCES identity(id), plays INTEGER NOT NULL, completions INTEGER NOT NULL,
  skips INTEGER NOT NULL, heard_ms INTEGER NOT NULL, first_ms INTEGER NOT NULL, last_ms INTEGER NOT NULL, taste REAL NOT NULL, taste_ms INTEGER NOT NULL) STRICT;
CREATE TABLE day_stat(day INTEGER NOT NULL, track_identity INTEGER NOT NULL REFERENCES identity(id), plays INTEGER NOT NULL, heard_ms INTEGER NOT NULL,
  PRIMARY KEY(day, track_identity)) STRICT, WITHOUT ROWID;
CREATE TABLE album_progress(album_id INTEGER PRIMARY KEY REFERENCES album(id) ON DELETE CASCADE, eligible INTEGER NOT NULL, completed INTEGER NOT NULL,
  best_session INTEGER NOT NULL, last_ms INTEGER) STRICT;
CREATE TABLE similar_edge(kind TEXT NOT NULL, from_identity INTEGER NOT NULL REFERENCES identity(id), to_identity INTEGER NOT NULL REFERENCES identity(id),
  signal TEXT NOT NULL, score REAL NOT NULL, updated_ms INTEGER NOT NULL, PRIMARY KEY(kind, from_identity, signal, to_identity)) STRICT, WITHOUT ROWID;
CREATE TABLE playlist(id INTEGER PRIMARY KEY, uid TEXT NOT NULL UNIQUE, source_id INTEGER REFERENCES source(id) ON DELETE CASCADE, remote_id TEXT,
  kind TEXT NOT NULL CHECK(kind IN ('manual','smart','generated')), name TEXT NOT NULL, updated_ms INTEGER NOT NULL, UNIQUE(source_id, remote_id)) STRICT;
CREATE TABLE playlist_item(playlist_id INTEGER NOT NULL REFERENCES playlist(id) ON DELETE CASCADE, position INTEGER NOT NULL,
  identity_id INTEGER NOT NULL REFERENCES identity(id), track_id INTEGER REFERENCES track(id) ON DELETE SET NULL,
  title TEXT NOT NULL, artist TEXT NOT NULL, reason_json TEXT, PRIMARY KEY(playlist_id, position)) STRICT, WITHOUT ROWID;
CREATE INDEX playlist_item_track ON playlist_item(track_id); -- else removing a source checks every playlist row per track
CREATE TABLE smart_rule(playlist_id INTEGER PRIMARY KEY REFERENCES playlist(id) ON DELETE CASCADE, rule_version INTEGER NOT NULL, rule_json TEXT NOT NULL,
  depends INTEGER NOT NULL, dirty INTEGER NOT NULL DEFAULT 1, seed INTEGER NOT NULL DEFAULT 0, evaluated_ms INTEGER, next_due_ms INTEGER) STRICT;
CREATE INDEX smart_dirty ON smart_rule(dirty, next_due_ms);
CREATE TABLE queue_state(id INTEGER PRIMARY KEY CHECK(id = 1), current_entry INTEGER, position_ms INTEGER NOT NULL, repeat_mode TEXT NOT NULL,
  shuffle_seed INTEGER, updated_ms INTEGER NOT NULL) STRICT;
CREATE TABLE queue_item(entry_id INTEGER PRIMARY KEY, play_order INTEGER NOT NULL, original_order INTEGER NOT NULL, source_uid TEXT NOT NULL,
  remote_id TEXT NOT NULL, identity_id INTEGER REFERENCES identity(id), title TEXT NOT NULL, artist TEXT NOT NULL, context TEXT) STRICT;
CREATE INDEX queue_order ON queue_item(play_order);
CREATE TABLE download(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, remote_id TEXT NOT NULL,
  quality TEXT NOT NULL, state TEXT NOT NULL CHECK(state IN ('queued','running','paused','done','failed')), path TEXT, bytes_done INTEGER NOT NULL DEFAULT 0,
  bytes_total INTEGER, sha256 TEXT, wanted_by TEXT NOT NULL, error TEXT, UNIQUE(source_id, remote_id, quality)) STRICT;
CREATE TABLE pending_write(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE, op TEXT NOT NULL,
  target TEXT NOT NULL, payload_json TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, next_try_ms INTEGER NOT NULL, UNIQUE(source_id, op, target)) STRICT;
CREATE TABLE scrobble_outbox(play_id INTEGER NOT NULL REFERENCES play(id) ON DELETE CASCADE, service TEXT NOT NULL, state TEXT NOT NULL
  CHECK(state IN ('waiting','sent','refused')), attempts INTEGER NOT NULL DEFAULT 0, next_try_ms INTEGER NOT NULL, PRIMARY KEY(play_id, service)) STRICT, WITHOUT ROWID;
CREATE TABLE fact(identity_id INTEGER NOT NULL REFERENCES identity(id), field TEXT NOT NULL, origin TEXT NOT NULL, value_json TEXT NOT NULL,
  confidence REAL NOT NULL CHECK(confidence BETWEEN 0 AND 1), fetched_ms INTEGER NOT NULL, PRIMARY KEY(identity_id, field, origin)) STRICT, WITHOUT ROWID;
CREATE TABLE lookup(service TEXT NOT NULL, request_key TEXT NOT NULL, state TEXT NOT NULL, tries INTEGER NOT NULL DEFAULT 0, next_try_ms INTEGER,
  PRIMARY KEY(service, request_key)) STRICT, WITHOUT ROWID;
CREATE TABLE lyrics(identity_id INTEGER NOT NULL REFERENCES identity(id), origin TEXT NOT NULL, synced INTEGER NOT NULL, lang TEXT NOT NULL DEFAULT '',
  body TEXT NOT NULL, fetched_ms INTEGER NOT NULL, PRIMARY KEY(identity_id, origin, lang)) STRICT, WITHOUT ROWID;
CREATE TABLE search_ref(rowid INTEGER PRIMARY KEY, kind TEXT NOT NULL, entity_id INTEGER NOT NULL, UNIQUE(kind, entity_id)) STRICT;
CREATE VIRTUAL TABLE search USING fts5(title, artist, album, content='', contentless_delete=1,
  tokenize='unicode61 remove_diacritics 2', prefix='2 3');
