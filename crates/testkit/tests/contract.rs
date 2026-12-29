//! Runs the contract suite against the fake, and proves that the suite notices what is wrong.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use rove_provider::{ErrorKind, Locality, ProviderError};
use rove_testkit::contract::{Options, Report, check};
use rove_testkit::{Call, FakeLibrary, FakeProvider, Fault, FeatureSet, run_for};
use rove_types::SourceId;

const LIMIT: Duration = Duration::from_secs(20);

fn fake() -> FakeProvider {
    FakeProvider::new(FakeLibrary::small(SourceId::new("home").unwrap()))
}

fn run(provider: &FakeProvider) -> Report {
    run_for(LIMIT, check(provider, &Options::default())).expect("nothing hangs")
}

#[test]
fn a_streaming_fake_with_every_feature_passes() {
    let provider = fake();
    let report = run(&provider);
    report.assert_passed();
    assert_eq!(report.skipped, [], "the small library covers every check");
    for call in Call::ALL {
        let handoff = matches!(
            call,
            Call::HandoffPlay | Call::HandoffPause | Call::HandoffResume
        );
        assert_eq!(provider.script().made(call) == 0, handoff, "{call:?}");
        assert_eq!(provider.script().running(call), 0, "{call:?}");
    }
}

#[test]
fn a_handoff_fake_passes() {
    let provider = fake().with_handoff();
    run(&provider).assert_passed();
    assert!(provider.script().made(Call::HandoffResume) > 0);
    assert_eq!(provider.script().made(Call::Open), 0);
}

#[test]
fn a_provider_without_features_passes() {
    let provider = fake()
        .with_features(FeatureSet::NONE)
        .with_locality(Locality::Local);
    run(&provider).assert_passed();
    assert_eq!(provider.script().made(Call::Search), 0);
}

#[test]
fn an_empty_library_passes_and_says_what_was_not_checked() {
    let provider = FakeProvider::new(FakeLibrary::empty(SourceId::new("home").unwrap()));
    let report = run(&provider);
    report.assert_passed();
    let skipped: Vec<_> = report.skipped.iter().map(|skipped| skipped.part).collect();
    assert!(skipped.contains(&"stream") && skipped.contains(&"features"));
}

#[test]
fn without_permission_nothing_is_changed() {
    let provider = fake();
    let options = Options {
        writes: false,
        ..Options::default()
    };
    let report = run_for(LIMIT, check(&provider, &options)).unwrap();
    report.assert_passed();
    let script = provider.script();
    for call in [Call::SaveQueue, Call::CreatePlaylist, Call::DeletePlaylist] {
        assert_eq!(script.made(call), 0, "{call:?}");
    }
    assert!(provider.plays().is_empty() && provider.playing().is_empty());
    assert!(
        report
            .skipped
            .iter()
            .any(|skipped| skipped.part == "playlists")
    );
}

/// Without this, the suite could pass everything.
#[test]
fn the_suite_notices_garbage_in_every_call() {
    for call in Call::ALL {
        // They answer nothing, and the contract has no way to ask for the state of the player.
        if matches!(call, Call::HandoffPause | Call::HandoffResume) {
            continue;
        }
        let provider = match call {
            Call::HandoffPlay => fake().with_handoff(),
            _ => fake(),
        };
        provider.script().always(call, Fault::Garbage);
        assert!(!run(&provider).violations.is_empty(), "{call:?}");
    }
}

#[test]
fn the_suite_notices_failing_calls() {
    for call in Call::ALL {
        let provider = match call {
            Call::HandoffPlay | Call::HandoffPause | Call::HandoffResume => fake().with_handoff(),
            _ => fake(),
        };
        let error = ProviderError::from(ErrorKind::ServerFault);
        provider.script().always(call, Fault::Error(error));
        assert!(!run(&provider).violations.is_empty(), "{call:?}");
    }
}

#[test]
fn private_text_in_an_error_is_noticed_and_not_repeated() {
    let provider = fake();
    let leak = ProviderError::new(ErrorKind::ServerFault, "login of canary failed");
    provider.script().next(Call::Probe, Fault::Error(leak));
    let options = Options {
        canaries: vec!["canary".to_owned()],
        ..Options::default()
    };
    let report = run_for(LIMIT, check(&provider, &options)).unwrap();
    let what = "an error contains a private text";
    assert!(report.violations.iter().any(|found| found.what == what));
    assert!(!format!("{report:?}").contains("canary"));
}

#[test]
fn a_hanging_provider_is_caught_by_the_time_limit() {
    let provider = fake();
    provider.script().always(Call::Item, Fault::Hang);
    let options = Options::default();
    assert_eq!(
        run_for(Duration::from_millis(50), check(&provider, &options)),
        None
    );
    assert_eq!(
        provider.script().running(Call::Item),
        0,
        "dropped with the suite"
    );
}
