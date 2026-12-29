//! Cancellation and checking a source through a provider that this test controls.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use common::{Bench, PATIENCE, listen, new_source, wait};
use rove_app::{Event, OperationOutcome, Rove};
use rove_provider::{
    ByteStream, Capabilities, Catalogue, ChangeBatch, Cursor, Descriptor, Features, Fut, Locality,
    Playback, Provider, ProviderError, StreamRequest, StreamSource,
};
use rove_types::{ArtworkRef, Capability, ErrorKind, Item, ItemKey, RoveError, SourceId};

/// Answers with `answer`, or never.
struct Server {
    descriptor: Descriptor,
    answer: Option<Result<Capabilities, ProviderError>>,
    started: Sender<()>,
    /// Lives as long as the probe.
    dropped: Sender<()>,
}

impl Provider for Server {
    fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }

    fn probe(&self) -> Fut<'_, Capabilities> {
        let held = self.dropped.clone();
        Box::pin(async move {
            let _tell = OnDrop(held);
            self.started.send(()).unwrap();
            match &self.answer {
                Some(answer) => answer.clone(),
                None => std::future::pending().await,
            }
        })
    }

    fn catalogue(&self) -> &dyn Catalogue {
        self
    }

    fn playback(&self) -> Playback<'_> {
        Playback::Stream(self)
    }

    fn features(&self) -> Features<'_> {
        Features::default()
    }
}

struct OnDrop(Sender<()>);

impl Drop for OnDrop {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

/// The tests here only probe. Every other part says that it is not supported.
impl Catalogue for Server {
    fn changes(&self, _: Option<Cursor>, _: u32) -> Fut<'_, ChangeBatch> {
        Box::pin(async { Err(ErrorKind::Unsupported.into()) })
    }

    fn item<'a>(&'a self, _: &'a ItemKey) -> Fut<'a, Item> {
        Box::pin(async { Err(ErrorKind::Unsupported.into()) })
    }

    fn artwork<'a>(&'a self, _: &'a ArtworkRef, _: Option<u32>) -> Fut<'a, Box<dyn ByteStream>> {
        Box::pin(async { Err(ErrorKind::Unsupported.into()) })
    }
}

impl StreamSource for Server {
    fn open<'a>(&'a self, _: &'a ItemKey, _: StreamRequest) -> Fut<'a, Box<dyn ByteStream>> {
        Box::pin(async { Err(ErrorKind::Unsupported.into()) })
    }
}

struct Setup {
    bench: Bench,
    rove: Arc<Rove>,
    source: SourceId,
    started: Receiver<()>,
    dropped: Receiver<()>,
}

fn setup(answer: Option<Result<Capabilities, ProviderError>>) -> Setup {
    let bench = Bench::new();
    let rove = bench.open();
    let source = rove.add_source(new_source(None)).unwrap();
    let (start, started) = channel();
    let (drop, dropped) = channel();
    let server = Arc::new(Server {
        descriptor: Descriptor {
            source: source.clone(),
            kind: "test".into(),
            locality: Locality::Remote,
        },
        answer,
        started: start,
        dropped: drop,
    });
    rove.providers().add(server.clone()).unwrap();
    assert!(rove.providers().add(server).is_err(), "one per source");
    Setup {
        bench,
        rove,
        source,
        started,
        dropped,
    }
}

fn finished(events: &Receiver<Event>) -> OperationOutcome {
    loop {
        if let Event::OperationFinished { outcome, .. } = events.recv_timeout(PATIENCE).unwrap() {
            return outcome;
        }
    }
}

#[test]
fn cancelling_ends_a_long_operation_and_drops_its_work() {
    let test = setup(None);
    let events = listen(&test.rove);
    let op = test.rove.new_operation();
    let check = test.rove.check_source(op, test.source.clone());
    test.started.recv_timeout(PATIENCE).unwrap();
    assert!(test.dropped.try_recv().is_err());
    assert!(test.rove.cancel(op));
    assert_eq!(wait(check), Err(RoveError::Cancelled));
    test.dropped.recv_timeout(PATIENCE).unwrap();
    assert_eq!(finished(&events), OperationOutcome::Cancelled);
    assert!(!test.rove.cancel(op), "it is over");
}

#[test]
fn an_id_can_be_cancelled_first_and_used_only_once() {
    let test = setup(None);
    let op = test.rove.new_operation();
    assert!(test.rove.cancel(op));
    let check = wait(test.rove.check_source(op, test.source.clone()));
    assert_eq!(check, Err(RoveError::Cancelled));
    assert!(test.started.try_recv().is_err(), "it never began");
    let again = wait(test.rove.check_source(op, test.source.clone()));
    assert!(matches!(again, Err(RoveError::InvalidInput { .. })));
}

#[test]
fn closing_cancels_what_is_running() {
    let test = setup(None);
    let op = test.rove.new_operation();
    let check = test.rove.check_source(op, test.source.clone());
    test.started.recv_timeout(PATIENCE).unwrap();
    test.rove.close().unwrap();
    assert_eq!(wait(check), Err(RoveError::Cancelled));
    assert!(test.rove.providers().get(&test.source).is_none());
}

#[test]
fn a_check_stores_the_answer() {
    let answer = Capabilities {
        server: Some("Test 1".to_owned()),
        extensions: vec![Capability {
            name: "formPost".into(),
            versions: vec![1, 2],
        }],
    };
    let test = setup(Some(Ok(answer.clone())));
    let events = listen(&test.rove);
    let op = test.rove.new_operation();
    let check = wait(test.rove.check_source(op, test.source.clone()));
    assert_eq!(check, Ok(answer.clone()));
    assert_eq!(finished(&events), OperationOutcome::Completed);
    test.rove.close().unwrap();

    let db = rove_db::Database::open(&test.bench.folder.path().join("rove.db")).unwrap();
    let stored = db
        .read(|conn| rove_db::repo::sources::capabilities(conn, &test.source))
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].capability, answer.extensions[0]);
    assert_eq!(stored[0].checked_ms, 1_000_000);
}

#[test]
fn failures_name_the_source() {
    let test = setup(Some(Err(ErrorKind::AuthRejected.into())));
    let events = listen(&test.rove);
    let op = test.rove.new_operation();
    let check = wait(test.rove.check_source(op, test.source.clone()));
    let Err(RoveError::Source {
        source_id, kind, ..
    }) = check
    else {
        panic!("{check:?}");
    };
    assert_eq!((source_id, kind), (test.source, ErrorKind::AuthRejected));
    assert_eq!(finished(&events), OperationOutcome::Failed);

    let unknown = SourceId::new("unknown").unwrap();
    let op = test.rove.new_operation();
    let check = wait(test.rove.check_source(op, unknown));
    assert!(matches!(check, Err(RoveError::NotFound { .. })));
}

#[test]
fn a_panic_ends_only_its_own_operation() {
    let test = setup(None);
    let events = listen(&test.rove);
    let op = test.rove.new_operation();
    let work = test.rove.run_operation(op, |_| async {
        if true {
            panic!("expected");
        }
        Ok(())
    });
    assert!(matches!(wait(work), Err(RoveError::Internal { .. })));
    assert_eq!(finished(&events), OperationOutcome::Failed);
    test.rove.close().unwrap();
}
