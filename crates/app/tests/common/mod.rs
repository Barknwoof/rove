//! Shared set-up. Each test file uses only part of it.
#![allow(dead_code)]

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rove_app::{Event, EventListener, NewSource, Platform, Rove};
use rove_platform::{
    Clock, Paths, Persistence, SecretBytes, SecretRef, SecretStore, SecretStoreError,
};
use rove_types::{Item, ItemKey, ItemKind, Secret, SourceId, Track};
use tempfile::TempDir;

/// Long enough for any slow machine. Only a failing test waits this long.
pub const PATIENCE: Duration = Duration::from_secs(20);

pub struct Folder(pub PathBuf);

impl Paths for Folder {
    fn data(&self) -> &Path {
        &self.0
    }
    fn cache(&self) -> &Path {
        &self.0
    }
    fn downloads(&self) -> &Path {
        &self.0
    }
    fn logs(&self) -> &Path {
        &self.0
    }
}

/// Stands still until told otherwise.
#[derive(Default)]
pub struct ManualClock(Mutex<Duration>);

impl ManualClock {
    pub fn advance(&self, time: Duration) {
        *self.0.lock().unwrap() += time;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_000) + self.monotonic()
    }
    fn monotonic(&self) -> Duration {
        *self.0.lock().unwrap()
    }
}

/// A store that outlives the session, like a real keychain, and can be locked.
pub struct Keychain {
    pub items: Mutex<HashMap<String, Vec<u8>>>,
    pub locked: Mutex<bool>,
    pub persistence: Persistence,
    /// The secret that was read last.
    pub last_read: Mutex<Option<Vec<u8>>>,
    /// Called once, after a secret was read and before the reader gets it.
    pub after_read: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Keychain {
    pub fn new(persistence: Persistence) -> Arc<Self> {
        Arc::new(Self {
            items: Mutex::default(),
            locked: Mutex::new(false),
            persistence,
            last_read: Mutex::default(),
            after_read: Mutex::default(),
        })
    }

    pub fn lock(&self, locked: bool) {
        *self.locked.lock().unwrap() = locked;
    }

    pub fn len(&self) -> usize {
        self.items.lock().unwrap().len()
    }

    fn check(&self) -> Result<(), SecretStoreError> {
        if *self.locked.lock().unwrap() {
            return Err(SecretStoreError::Denied("locked for alice".to_owned()));
        }
        Ok(())
    }
}

impl SecretStore for Keychain {
    fn set(&self, reference: &SecretRef, secret: &SecretBytes) -> Result<(), SecretStoreError> {
        self.check()?;
        let (name, value) = (reference.as_str().to_owned(), secret.expose().to_vec());
        self.items.lock().unwrap().insert(name, value);
        Ok(())
    }
    fn get(&self, reference: &SecretRef) -> Result<Option<SecretBytes>, SecretStoreError> {
        self.check()?;
        let found = self.items.lock().unwrap().get(reference.as_str()).cloned();
        self.last_read.lock().unwrap().clone_from(&found);
        let after = self.after_read.lock().unwrap().take();
        if let Some(after) = after {
            after();
        }
        Ok(found.map(SecretBytes::new))
    }
    fn delete(&self, reference: &SecretRef) -> Result<(), SecretStoreError> {
        self.check()?;
        self.items.lock().unwrap().remove(reference.as_str());
        Ok(())
    }
    fn persistence(&self) -> Persistence {
        self.persistence
    }
}

pub struct Bench {
    pub folder: TempDir,
    pub clock: Arc<ManualClock>,
    pub secrets: Arc<Keychain>,
}

impl Bench {
    pub fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            clock: Arc::default(),
            secrets: Keychain::new(Persistence::Persistent),
        }
    }

    pub fn platform(&self) -> Platform {
        Platform {
            paths: Arc::new(Folder(self.folder.path().to_owned())),
            secrets: self.secrets.clone(),
            secret_fallback: None,
            clock: self.clock.clone(),
        }
    }

    pub fn open(&self) -> Arc<Rove> {
        Rove::open(self.platform()).unwrap()
    }
}

pub struct Forward(Sender<Event>);

impl EventListener for Forward {
    fn on_event(&self, event: Event) {
        // The test may be over.
        let _ = self.0.send(event);
    }
}

pub fn listen(rove: &Rove) -> Receiver<Event> {
    let (sender, receiver) = channel();
    rove.set_event_listener(Some(Arc::new(Forward(sender))));
    receiver
}

pub fn wait<T>(future: impl Future<Output = T>) -> T {
    // A runtime of the test, so that this also proves that any executor will do.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(future)
}

pub fn new_source(credential: Option<&str>) -> NewSource {
    NewSource {
        kind: "test".to_owned(),
        name: "Home".to_owned(),
        config_json: "{}".to_owned(),
        credential: credential.map(|text| Secret::new(text.to_owned())),
    }
}

pub fn track(source: &SourceId, number: u32) -> Item {
    let key = ItemKey::new(source.clone(), ItemKind::Track, number.to_string());
    Item::Track(Box::new(Track::new(
        key,
        format!("Track {number:06}"),
        "Band",
    )))
}

pub fn tracks(source: &SourceId, numbers: std::ops::Range<u32>) -> Vec<Item> {
    numbers.map(|number| track(source, number)).collect()
}
