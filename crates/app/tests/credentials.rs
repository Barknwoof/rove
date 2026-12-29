//! Secrets go to the platform's store and nowhere else.
#![allow(clippy::unwrap_used)]

mod common;

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::Mutex;

use common::{Bench, Keychain, new_source};
use rove_app::{CredentialCleanup, SecretState};
use rove_platform::{Persistence, SecretStoreError};
use rove_types::{RoveError, Secret, SecretErrorKind, SourceId};
use tracing::field::{Field, Visit};

const CANARY: &str = "canary-7f3a-password";

/// Keeps every log line of this test program, from every thread.
struct Capture;

static LOG: Mutex<String> = Mutex::new(String::new());

impl Visit for Capture {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        write!(LOG.lock().unwrap(), "{field}={value:?} ").unwrap();
    }
}

impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        span.record(&mut Capture);
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, values: &tracing::span::Record<'_>) {
        values.record(&mut Capture);
    }
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut Capture);
        LOG.lock().unwrap().push('\n');
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

fn capture_logs() {
    // Another test of this program may have been first.
    let _ = tracing::subscriber::set_global_default(Capture);
}

/// Looks through the database, its log and everything else in the data directory.
fn assert_not_on_disk(bench: &Bench) {
    let mut files = 0;
    for entry in std::fs::read_dir(bench.folder.path()).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        let found = bytes
            .windows(CANARY.len())
            .any(|window| window == CANARY.as_bytes());
        assert!(!found);
        files += 1;
    }
    assert!(files > 0);
}

fn credential_ref(bench: &Bench, id: &SourceId) -> Option<String> {
    let db = rove_db::Database::open(&bench.folder.path().join("rove.db")).unwrap();
    let source = db
        .read(|conn| rove_db::repo::sources::get(conn, id))
        .unwrap();
    source.unwrap().credential_ref
}

#[test]
fn only_a_reference_reaches_the_database_and_nothing_the_logs() {
    capture_logs();
    let bench = Bench::new();
    let rove = bench.open();
    let id = rove.add_source(new_source(Some(CANARY))).unwrap();
    let sources = rove.sources().unwrap();
    assert!(sources[0].has_credential);
    assert!(!format!("{sources:?}").contains(CANARY));
    assert!(!format!("{:?}", new_source(Some(CANARY))).contains(CANARY));
    // With the write-ahead log still in place.
    assert_not_on_disk(&bench);
    rove.close().unwrap();
    assert_not_on_disk(&bench);

    let items = bench.secrets.items.lock().unwrap().clone();
    let reference = credential_ref(&bench, &id).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[&reference], CANARY.as_bytes());
    assert!(!reference.contains(id.as_str()), "it must say nothing");

    // Opening again must not take the login for a leftover.
    let rove = bench.open();
    rove.close().unwrap();
    assert_eq!(bench.secrets.len(), 1);

    let rove = bench.open();
    assert_eq!(rove.remove_source(&id), Ok(CredentialCleanup::Deleted));
    assert_eq!(bench.secrets.len(), 0);
    rove.close().unwrap();

    let log = LOG.lock().unwrap();
    assert!(log.contains("source added"), "the capture works: {log}");
    assert!(!log.contains(CANARY));
}

#[test]
fn a_new_login_replaces_the_old_one() {
    let bench = Bench::new();
    let rove = bench.open();
    let id = rove.add_source(new_source(Some("first"))).unwrap();
    let new = Some(Secret::new(CANARY.to_owned()));
    let replaced = rove.set_source_credential(&id, new);
    assert_eq!(replaced, Ok(CredentialCleanup::Deleted));
    let held: Vec<_> = bench
        .secrets
        .items
        .lock()
        .unwrap()
        .values()
        .cloned()
        .collect();
    assert_eq!(held, [CANARY.as_bytes()]);

    let removed = rove.set_source_credential(&id, None);
    assert_eq!(removed, Ok(CredentialCleanup::Deleted));
    assert_eq!(bench.secrets.len(), 0);
    assert!(!rove.sources().unwrap()[0].has_credential);
    assert_eq!(rove.remove_source(&id), Ok(CredentialCleanup::None));
}

#[test]
fn a_failed_save_leaves_neither_a_source_nor_a_secret() {
    capture_logs();
    let bench = Bench::new();
    let rove = bench.open();
    bench.secrets.lock(true);
    assert_eq!(
        rove.add_source(new_source(Some(CANARY))),
        Err(RoveError::Secrets {
            kind: SecretErrorKind::Denied
        })
    );
    bench.secrets.lock(false);
    let mut broken = new_source(Some(CANARY));
    broken.config_json = "not json".to_owned();
    assert!(matches!(
        rove.add_source(broken),
        Err(RoveError::InvalidInput { .. })
    ));
    let nobody = SourceId::new("nobody").unwrap();
    let lost = rove.set_source_credential(&nobody, Some(Secret::new(CANARY.to_owned())));
    assert!(matches!(lost, Err(RoveError::NotFound { .. })));
    assert!(rove.sources().unwrap().is_empty());
    assert_eq!(bench.secrets.len(), 0);
    // The store's own message named an account.
    assert!(!LOG.lock().unwrap().contains("alice"));
}

#[test]
fn a_login_that_could_not_be_deleted_goes_at_the_next_start() {
    let bench = Bench::new();
    let rove = bench.open();
    let id = rove.add_source(new_source(Some(CANARY))).unwrap();
    bench.secrets.lock(true);
    assert_eq!(rove.remove_source(&id), Ok(CredentialCleanup::Pending));
    bench.secrets.lock(false);
    rove.close().unwrap();
    assert_eq!(bench.secrets.len(), 1);

    // A session with a lesser store must not believe that it deleted anything.
    let mut platform = bench.platform();
    platform.secrets = Keychain::new(Persistence::SessionOnly);
    rove_app::Rove::open(platform).unwrap().close().unwrap();
    assert_eq!(bench.secrets.len(), 1);

    // Closing waits for the clean-up that opening began.
    bench.open().close().unwrap();
    assert_eq!(bench.secrets.len(), 0);
}

#[test]
fn a_lesser_store_is_reported() {
    let bench = Bench::new();
    assert_eq!(
        bench.open().secret_state(),
        SecretState {
            persistence: Persistence::Persistent,
            fallback: None,
        }
    );
    let mut platform = Bench::new().platform();
    platform.secrets = Arc::new(rove_platform::SessionOnlySecrets::new());
    platform.secret_fallback = Some(SecretStoreError::Unavailable("no D-Bus".to_owned()));
    let folder = tempfile::tempdir().unwrap();
    platform.paths = Arc::new(common::Folder(folder.path().to_owned()));
    let rove = rove_app::Rove::open(platform).unwrap();
    assert_eq!(
        rove.secret_state(),
        SecretState {
            persistence: Persistence::SessionOnly,
            fallback: Some(SecretErrorKind::Unavailable),
        }
    );
    let id = rove.add_source(new_source(Some(CANARY))).unwrap();
    assert_eq!(rove.remove_source(&id), Ok(CredentialCleanup::Deleted));
}
