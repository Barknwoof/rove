//! What the fake does beyond the contract: faults, time and a library that changes.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::task::Poll;
use std::time::{Duration, UNIX_EPOCH};

use rove_platform::Clock;
use rove_provider::{ChangeBatch, Cursor, ErrorKind, Playback, Provider, ProviderError, ScanKind};
use rove_provider::{Quality, StreamRequest, StreamStart};
use rove_testkit::{Call, FakeLibrary, FakeProvider, Fault, VirtualClock, now, poll_once, run_for};
use rove_types::{Item, ItemKey, ItemKind, SourceId, Track};

const SECOND: Duration = Duration::from_secs(1);

fn fake() -> FakeProvider {
    FakeProvider::new(FakeLibrary::small(SourceId::new("home").unwrap()))
}

fn scan(provider: &FakeProvider, mut after: Option<Cursor>, limit: u32) -> Vec<ChangeBatch> {
    let mut batches = Vec::new();
    loop {
        let batch = now(provider.catalogue().changes(after, limit)).unwrap();
        after = Some(batch.next.clone());
        let more = batch.more;
        batches.push(batch);
        if !more {
            return batches;
        }
    }
}

fn keys(batches: &[ChangeBatch]) -> BTreeSet<ItemKey> {
    let items = batches.iter().flat_map(|batch| &batch.items);
    items.map(|item| item.key().clone()).collect()
}

#[test]
fn faults_are_used_once_each_and_in_order() {
    let provider = fake();
    let slow_down = ProviderError::from(ErrorKind::RateLimited).with_retry_after(SECOND);
    let script = provider.script();
    script.always(Call::Probe, Fault::Error(ErrorKind::Offline.into()));
    script.next(Call::Probe, Fault::Error(slow_down.clone()));
    script.next(Call::Probe, Fault::Error(ErrorKind::Timeout.into()));
    let kinds = [(); 3].map(|()| now(provider.probe()).unwrap_err());
    assert_eq!(kinds[0], slow_down);
    assert_eq!(kinds[1].kind, ErrorKind::Timeout);
    assert_eq!(kinds[2].kind, ErrorKind::Offline);
    assert!(provider.features().search.is_none(), "no probe succeeded");
    script.clear();
    now(provider.probe()).unwrap();
    assert!(provider.features().search.is_some());
    assert_eq!(script.made(Call::Probe), 4);
}

#[test]
fn a_delay_follows_the_virtual_clock() {
    let provider = fake();
    provider
        .script()
        .next(Call::Probe, Fault::Delay(5 * SECOND));
    let mut probe = provider.probe();
    assert!(poll_once(&mut probe).is_pending());
    provider.clock().advance(4 * SECOND);
    assert!(poll_once(&mut probe).is_pending());
    provider.clock().advance(SECOND);
    assert!(matches!(poll_once(&mut probe), Poll::Ready(Ok(_))));
}

#[test]
fn advancing_wakes_a_sleeper_on_another_thread() {
    let clock = VirtualClock::new();
    let sleep = clock.sleep(SECOND);
    let sleeper = std::thread::spawn(move || run_for(20 * SECOND, sleep));
    clock.advance(SECOND);
    assert_eq!(sleeper.join().unwrap(), Some(()));
}

#[test]
fn the_wall_clock_can_jump_and_the_monotonic_one_cannot() {
    let clock = VirtualClock::new();
    let start = clock.now();
    clock.advance(SECOND);
    clock.shift_wall_clock(-60_000);
    assert_eq!(start.duration_since(clock.now()).unwrap(), 59 * SECOND);
    assert_eq!(clock.monotonic(), SECOND);
    let ms = clock.now().duration_since(UNIX_EPOCH).unwrap().as_millis();
    assert_eq!(i64::try_from(ms).unwrap(), clock.now_ms());
}

#[test]
fn a_hanging_call_is_gone_once_it_is_dropped() {
    let provider = fake();
    provider.script().next(Call::Probe, Fault::Hang);
    let mut probe = provider.probe();
    assert!(poll_once(&mut probe).is_pending());
    provider.clock().advance(1_000_000 * SECOND);
    assert!(poll_once(&mut probe).is_pending());
    assert_eq!(provider.script().running(Call::Probe), 1);
    drop(probe);
    assert_eq!(provider.script().running(Call::Probe), 0);
    now(provider.probe()).unwrap();
}

#[test]
fn both_kinds_of_panic_leave_the_fake_usable() {
    let provider = fake();
    provider.script().next(Call::Probe, Fault::PanicAtOnce);
    let call = catch_unwind(AssertUnwindSafe(|| drop(provider.probe())));
    assert!(call.is_err(), "before there is a future");

    provider.script().next(Call::Probe, Fault::Panic);
    let mut probe = provider.probe();
    let poll = catch_unwind(AssertUnwindSafe(|| drop(poll_once(&mut probe))));
    assert!(poll.is_err(), "while it runs");
    drop(probe);
    assert_eq!(provider.script().running(Call::Probe), 0);
    now(provider.probe()).unwrap();
}

#[test]
fn a_fault_can_hit_a_stream_that_is_already_open() {
    let provider = fake();
    let track = provider_track(&provider);
    let Playback::Stream(source) = provider.playback() else {
        panic!("expected a stream");
    };
    let request = StreamRequest {
        start: StreamStart::Byte(0),
        quality: Quality::Original,
    };
    let mut body = now(source.open(&track, request)).unwrap();
    let mut buf = [0; 100];
    assert_eq!(now(body.read(&mut buf)).unwrap(), 100);
    provider
        .script()
        .next(Call::Read, Fault::Error(ErrorKind::Offline.into()));
    assert_eq!(
        now(body.read(&mut buf)).unwrap_err().kind,
        ErrorKind::Offline
    );
    assert_eq!(
        now(body.read(&mut buf)).unwrap(),
        100,
        "it goes on after that"
    );
}

fn provider_track(provider: &FakeProvider) -> ItemKey {
    let found = keys(&scan(provider, None, 100));
    found
        .into_iter()
        .find(|key| key.kind == ItemKind::Track)
        .unwrap()
}

#[test]
fn changes_during_a_scan_come_with_the_next_run() {
    let provider = fake();
    let first = now(provider.catalogue().changes(None, 2)).unwrap();
    assert!(first.more);
    let gone = provider_track(&provider);
    let new = ItemKey::new(gone.source.clone(), ItemKind::Track, "new");
    provider.remove(&gone);
    provider.put(Item::Track(Box::new(Track::new(
        new.clone(),
        "New",
        "Band",
    ))));

    let rest = scan(&provider, Some(first.next.clone()), 2);
    assert!(rest.iter().all(|batch| batch.scan == ScanKind::Full));
    assert!(keys(&rest).contains(&gone) && !keys(&rest).contains(&new));

    let next = scan(&provider, rest.last().map(|batch| batch.next.clone()), 2);
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].scan, ScanKind::Incremental);
    assert_eq!(keys(&next), BTreeSet::from([new]));
    assert_eq!(next[0].removed, [gone]);
}

#[test]
fn an_interrupted_run_can_be_resumed_and_a_batch_read_again() {
    let provider = fake();
    let whole = scan(&provider, None, 3);
    assert!(whole.len() > 2);
    let again = scan(&provider, Some(whole[0].next.clone()), 3);
    assert_eq!(again, whole[1..]);
}

#[test]
fn forgotten_cursors_start_a_full_run() {
    let provider = fake();
    let whole = scan(&provider, None, 5);
    provider.forget_cursors();
    for old in [&whole[0], whole.last().unwrap()] {
        let batches = scan(&provider, Some(old.next.clone()), 5);
        assert_eq!(batches[0].scan, ScanKind::Full);
        assert_eq!(keys(&batches), keys(&whole));
    }
}
