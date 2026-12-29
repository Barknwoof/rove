//! Shared set-up. Each test file uses only part of it.
#![allow(dead_code)]

use rove_db::repo::sources::{self, Source};
use rove_db::repo::{catalogue, sync_state};
use rove_db::{Database, DbError, WriteTx};
use rove_types::{Album, AlbumRef, Artist, ItemKey, ItemKind, SourceId, Track};
use tempfile::TempDir;

pub const SCOPE: &str = "catalogue";

pub struct Store {
    pub folder: TempDir,
    pub db: Database,
}

impl Store {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let db = Database::open(&folder.path().join("rove.db")).unwrap();
        Self { folder, db }
    }

    /// A store with one source for each name given.
    pub fn with(names: &[&str]) -> Self {
        let store = Self::new();
        for name in names {
            let source = source(name);
            store.db.write(move |tx| sources::add(tx, &source)).unwrap();
        }
        store
    }

    /// Stores items under a new generation.
    pub fn scan(
        &self,
        source: &SourceId,
        work: impl FnOnce(&mut catalogue::Batch<'_>) -> Result<(), DbError> + Send + 'static,
    ) {
        let source = source.clone();
        self.db
            .write(move |tx: &WriteTx<'_>| {
                let generation = sync_state::start_full(tx, &source, SCOPE)?;
                catalogue::batch(tx, &source, generation, work)
            })
            .unwrap();
    }

    pub fn number(&self, sql: &str) -> i64 {
        self.db
            .read(|conn| Ok(conn.query_row(sql, [], |row| row.get(0))?))
            .unwrap()
    }
}

pub fn id(name: &str) -> SourceId {
    SourceId::new(name).unwrap()
}

pub fn source(name: &str) -> Source {
    Source {
        id: id(name),
        kind: "test".to_owned(),
        name: name.to_owned(),
        config_json: "{}".to_owned(),
        credential_ref: None,
        enabled: true,
    }
}

pub fn key(source: &str, kind: ItemKind, remote: &str) -> ItemKey {
    ItemKey::new(id(source), kind, remote)
}

pub fn artist(source: &str, remote: &str, name: &str) -> Artist {
    Artist::new(key(source, ItemKind::Artist, remote), name)
}

pub fn album(source: &str, remote: &str, title: &str) -> Album {
    Album::new(key(source, ItemKind::Album, remote), title, "Band")
}

pub fn track(source: &str, remote: &str, title: &str, duration_ms: u64) -> Track {
    let track = Track::new(key(source, ItemKind::Track, remote), title, "Band");
    Track {
        duration_ms,
        ..track
    }
}

pub fn on_album(track: Track, album: &Album, number: u32) -> Track {
    let album = AlbumRef {
        key: album.key.clone(),
        title: album.title.clone(),
    };
    Track {
        album: Some(album),
        number: Some(number),
        ..track
    }
}
