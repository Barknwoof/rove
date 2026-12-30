//! One misbehaving provider must leave the other sources and the session usable
//! (docs/ARCHITECTURE.md section 5).
#![allow(clippy::unwrap_used)]

mod common;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use common::{Bench, PATIENCE, listen, new_source, tracks};
use rove_app::{Event, OpId, OperationOutcome, PageAnswer, Rove, TrackOrder, ViewKind};
use rove_provider::{ChangeBatch, ErrorKind};
use rove_testkit::{Call, FakeLibrary, FakeProvider, Fault, run_for};
use rove_types::{RoveError, SourceId};

type Batch = Pin<Box<dyn Future<Output = Result<ChangeBatch, RoveError>> + Send>>;

struct Two {
    bench: Bench,
    rove: Arc<Rove>,
    bad: Source,
    good: Source,
}

struct Source {
    id: SourceId,
    provider: Arc<FakeProvider>,
}

fn add(rove: &Rove) -> Source {
    let id = rove.add_source(new_source(None)).unwrap();
    let provider = Arc::new(FakeProvider::new(FakeLibrary::small(id.clone())));
    rove.providers().add(provider.clone()).unwrap();
    Source { id, provider }
}

fn two_sources() -> Two {
    let bench = Bench::new();
    let rove = bench.open();
    let (bad, good) = (add(&rove), add(&rove));
    Two {
        bench,
        rove,
        bad,
        good,
    }
}

/// Fails the test instead of hanging it.
fn soon<T>(future: impl Future<Output = T>) -> T {
    run_for(PATIENCE, future).expect("the session hangs")
}

fn check(rove: &Arc<Rove>, source: &Source) -> Result<(), RoveError> {
    let op = rove.new_operation();
    soon(rove.check_source(op, source.id.clone())).map(drop)
}

/// Reads from a provider in the way a sync will: as an operation of the session.
fn first_batch(rove: &Rove, source: &Source, op: OpId) -> Batch {
    let provider = rove.providers().get(&source.id).unwrap();
    let id = source.id.clone();
    Box::pin(rove.run_operation(op, move |_| async move {
        let batch = provider.catalogue().changes(None, 100).await;
        batch.map_err(|error| error.for_source(id))
    }))
}

fn outcome(events: &Receiver<Event>, op: OpId) -> OperationOutcome {
    loop {
        match events.recv_timeout(PATIENCE).unwrap() {
            Event::OperationFinished { op: ended, outcome } if ended == op => return outcome,
            _ => {}
        }
    }
}

/// Uses every part of the session that a client needs, and the good source.
fn assert_usable(two: &Two) {
    let Two { rove, good, .. } = two;
    check(rove, good).unwrap();
    let batch = soon(first_batch(rove, good, rove.new_operation())).unwrap();
    rove.store_items(&good.id, batch.items).unwrap();
    rove.store_items(&good.id, tracks(&good.id, 0..3)).unwrap();
    let view = rove.open_view(ViewKind::Tracks(TrackOrder::Title)).unwrap();
    let page = rove.page(view.id, view.version, 0, 200).unwrap();
    assert!(matches!(page, PageAnswer::Page(page) if page.total == view.total));
    rove.close_view(view.id);
    let mut config = rove.config();
    config.playback.volume_percent = 42;
    rove.set_config(config).unwrap();
    assert_eq!(rove.sources().unwrap().len(), 2);
}

#[test]
fn a_panicking_provider_fails_alone() {
    let two = two_sources();
    let events = listen(&two.rove);
    let script = two.bad.provider.script();
    for fault in [Fault::Panic, Fault::PanicAtOnce] {
        script.always(Call::Probe, fault.clone());
        script.always(Call::Changes, fault);
        // More often than there are worker threads.
        for _ in 0..8 {
            let op = two.rove.new_operation();
            let probe = soon(two.rove.check_source(op, two.bad.id.clone()));
            assert!(
                matches!(probe, Err(RoveError::Internal { .. })),
                "{probe:?}"
            );
            assert_eq!(outcome(&events, op), OperationOutcome::Failed);
            let op = two.rove.new_operation();
            let batch = soon(first_batch(&two.rove, &two.bad, op));
            assert!(matches!(batch, Err(RoveError::Internal { .. })));
        }
        assert_usable(&two);
    }
    // The bad source itself recovers too.
    script.clear();
    check(&two.rove, &two.bad).unwrap();
    two.rove.close().unwrap();
}

#[test]
fn a_hanging_provider_blocks_nothing_and_can_be_cancelled() {
    let two = two_sources();
    let script = two.bad.provider.script();
    script.always(Call::Probe, Fault::Hang);
    let ops: Vec<_> = (0..16).map(|_| two.rove.new_operation()).collect();
    let hanging: Vec<_> = ops
        .iter()
        .map(|&op| two.rove.check_source(op, two.bad.id.clone()))
        .collect();
    assert_usable(&two);

    for &op in &ops {
        assert!(two.rove.cancel(op));
    }
    for check in hanging {
        assert_eq!(soon(check), Err(RoveError::Cancelled));
    }
    assert_eq!(script.running(Call::Probe), 0, "the work is gone as well");
    assert_usable(&two);
    two.rove.close().unwrap();
}

#[test]
fn a_hanging_provider_does_not_hold_up_closing() {
    let two = two_sources();
    let script = two.bad.provider.script();
    script.always(Call::Changes, Fault::Hang);
    let hanging = first_batch(&two.rove, &two.bad, two.rove.new_operation());
    let started = std::time::Instant::now();
    two.rove.close().unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "within the limit"
    );
    assert_eq!(soon(hanging), Err(RoveError::Cancelled));

    // Nothing was damaged on disk.
    drop(two.rove);
    assert_eq!(two.bench.open().sources().unwrap().len(), 2);
}

#[test]
fn a_source_with_a_hanging_call_can_be_removed() {
    let two = two_sources();
    two.bad.provider.script().always(Call::Probe, Fault::Hang);
    let op = two.rove.new_operation();
    let hanging = two.rove.check_source(op, two.bad.id.clone());
    // The source is removed while the call hangs, not before it has started.
    let asked = std::time::Instant::now();
    while two.bad.provider.script().running(Call::Probe) == 0 {
        assert!(asked.elapsed() < PATIENCE, "the source is never asked");
        std::thread::sleep(Duration::from_millis(1));
    }
    two.rove.remove_source(&two.bad.id).unwrap();
    check(&two.rove, &two.good).unwrap();
    assert!(two.rove.cancel(op));
    assert_eq!(soon(hanging), Err(RoveError::Cancelled));
    two.rove.close().unwrap();
}

#[test]
fn errors_and_garbage_from_one_source_stay_there() {
    let two = two_sources();
    let script = two.bad.provider.script();
    script.next(Call::Probe, Fault::Error(ErrorKind::ServerFault.into()));
    let failed = check(&two.rove, &two.bad);
    assert!(matches!(failed, Err(RoveError::Source { source_id, .. }) if source_id == two.bad.id));

    // An answer of control characters and nameless extensions.
    script.next(Call::Probe, Fault::Garbage);
    drop(check(&two.rove, &two.bad));
    // Items of a source that does not exist are refused, not stored.
    script.next(Call::Changes, Fault::Garbage);
    let op = two.rove.new_operation();
    let garbage = soon(first_batch(&two.rove, &two.bad, op)).unwrap();
    assert!(two.rove.store_items(&two.bad.id, garbage.items).is_err());
    assert_usable(&two);
    two.rove.close().unwrap();
}
