//! The surface as a client uses it, with the client's objects written in Rust.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::future::Future;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rove_ffi::{
    AppPaths, CoreError, CoreEvent, CoreEventListener, CredentialCleanup, NewSource, PageAnswer,
    PlatformSecretStore, RoveCore, SecretPersistence, SecretProblem, SecretState,
    SecretStoreFailure, StorageProblem, Theme, TrackOrder, ViewKind, ViewRows, core_version,
};
use tempfile::TempDir;

const CANARY: &str = "canary-91bd-password";

#[derive(Default)]
struct Keychain {
    items: Mutex<HashMap<String, Vec<u8>>>,
    broken: bool,
}

impl PlatformSecretStore for Keychain {
    fn set(&self, reference: String, secret: Vec<u8>) -> Result<(), SecretStoreFailure> {
        self.items.lock().unwrap().insert(reference, secret);
        Ok(())
    }
    fn get(&self, reference: String) -> Result<Option<Vec<u8>>, SecretStoreFailure> {
        Ok(self.items.lock().unwrap().get(&reference).cloned())
    }
    fn delete(&self, reference: String) -> Result<(), SecretStoreFailure> {
        self.items.lock().unwrap().remove(&reference);
        Ok(())
    }
    fn persistence(&self) -> Result<SecretPersistence, SecretStoreFailure> {
        if self.broken {
            Err(SecretStoreFailure::Denied)
        } else {
            Ok(SecretPersistence::Persistent)
        }
    }
}

struct Listener(Sender<CoreEvent>);

impl CoreEventListener for Listener {
    fn on_event(&self, event: CoreEvent) {
        let _ = self.0.send(event);
    }
}

fn wait<T>(future: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(future)
}

fn paths(folder: &TempDir) -> AppPaths {
    let path = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    AppPaths {
        data: path("data"),
        cache: path("cache"),
        downloads: path("downloads"),
        logs: path("logs"),
    }
}

fn open(folder: &TempDir, secrets: Arc<Keychain>) -> (Arc<RoveCore>, Receiver<CoreEvent>) {
    let (sender, events) = channel();
    let listener = Arc::new(Listener(sender));
    let core = wait(RoveCore::open(paths(folder), Some(secrets), Some(listener))).unwrap();
    (core, events)
}

fn next(events: &Receiver<CoreEvent>) -> CoreEvent {
    events.recv_timeout(Duration::from_secs(20)).unwrap()
}

#[test]
fn settings_and_events_cross_and_survive_a_restart() {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = open(&folder, Arc::default());
    let mut config = core.config();
    config.appearance.theme = Theme::Dark;
    config.appearance.accent = rove_ffi::Accent::Tide;
    config.playback.volume_percent = 12;
    wait(core.set_config(config.clone())).unwrap();
    assert_eq!(core.config(), config);
    assert_eq!(next(&events), CoreEvent::ConfigChanged);
    config.playback.volume_percent = 200;
    let refused = wait(core.set_config(config.clone()));
    assert!(matches!(refused, Err(CoreError::Settings { .. })));
    wait(core.shutdown()).unwrap();
    wait(core.shutdown()).unwrap();
    assert!(matches!(
        wait(core.sources()),
        Err(CoreError::Storage {
            problem: StorageProblem::Closed,
            ..
        })
    ));

    let (core, _events) = open(&folder, Arc::default());
    config.playback.volume_percent = 12;
    assert_eq!(core.config(), config);
    assert_eq!(core_version().version, env!("CARGO_PKG_VERSION"));
}

#[test]
fn a_login_reaches_only_the_clients_store() {
    let folder = tempfile::tempdir().unwrap();
    let keychain = Arc::new(Keychain::default());
    let (core, events) = open(&folder, keychain.clone());
    let state = SecretState {
        persistence: SecretPersistence::Persistent,
        fallback: None,
    };
    assert_eq!(core.secret_state(), state);
    let id = wait(core.add_source(NewSource {
        kind: "opensubsonic".to_owned(),
        name: "Home".to_owned(),
        config_json: "{}".to_owned(),
        credential: Some(CANARY.to_owned()),
    }))
    .unwrap();
    assert_eq!(next(&events), CoreEvent::SourcesChanged);
    let sources = wait(core.sources()).unwrap();
    assert!(sources[0].id == id && sources[0].has_credential);
    assert!(!format!("{sources:?}").contains(CANARY));
    let held: Vec<_> = keychain.items.lock().unwrap().values().cloned().collect();
    assert_eq!(held, [CANARY.as_bytes()]);
    for file in std::fs::read_dir(folder.path().join("data")).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        assert!(
            !bytes
                .windows(CANARY.len())
                .any(|part| part == CANARY.as_bytes())
        );
    }
    let removed = wait(core.remove_source(id));
    assert_eq!(removed, Ok(CredentialCleanup::Deleted));
    assert!(keychain.items.lock().unwrap().is_empty());
}

#[test]
fn a_missing_store_is_reported_and_a_broken_one_refused() {
    let folder = tempfile::tempdir().unwrap();
    let core = wait(RoveCore::open(paths(&folder), None, None)).unwrap();
    let state = SecretState {
        persistence: SecretPersistence::SessionOnly,
        fallback: Some(SecretProblem::Unavailable),
    };
    assert_eq!(core.secret_state(), state);
    wait(core.shutdown()).unwrap();

    let broken = Arc::new(Keychain {
        broken: true,
        ..Keychain::default()
    });
    let refused = wait(RoveCore::open(paths(&folder), Some(broken), None));
    let expected = CoreError::Secrets {
        problem: SecretProblem::Denied,
    };
    assert_eq!(refused.err(), Some(expected));
}

#[test]
fn views_and_operations_answer_on_an_empty_library() {
    let folder = tempfile::tempdir().unwrap();
    let (core, events) = open(&folder, Arc::default());
    let order = TrackOrder::Title;
    let view = wait(core.open_view(ViewKind::Tracks { order })).unwrap();
    let page = wait(core.page(view.id, view.version, 0, 200)).unwrap();
    let expected = PageAnswer::Page {
        version: view.version,
        offset: 0,
        total: 0,
        rows: ViewRows::Tracks { rows: Vec::new() },
    };
    assert_eq!(page, expected);
    let stale = wait(core.page(view.id, view.version + 1, 0, 200)).unwrap();
    assert_eq!(
        stale,
        PageAnswer::Stale {
            version: view.version
        }
    );
    core.close_view(view.id);
    let closed = wait(core.page(view.id, view.version, 0, 200));
    assert!(matches!(closed, Err(CoreError::NotFound { .. })));

    let op = core.new_operation();
    assert!(core.cancel(op));
    let check = wait(core.check_source(op, "unknown".to_owned()));
    assert_eq!(check, Err(CoreError::Cancelled));
    assert!(!core.cancel(op));
    let outcome = rove_ffi::OperationOutcome::Cancelled;
    assert_eq!(next(&events), CoreEvent::OperationFinished { op, outcome });
}

#[test]
fn relative_paths_are_refused() {
    let wrong = AppPaths {
        data: "data".to_owned(),
        cache: String::new(),
        downloads: String::new(),
        logs: String::new(),
    };
    let refused = wait(RoveCore::open(wrong, None, None));
    assert!(matches!(refused, Err(CoreError::InvalidInput { .. })));
}
