//! One suite that every provider must pass.
//!
//! ```
//! use rove_testkit::{FakeLibrary, FakeProvider, contract, run_for};
//! # let source = rove_types::SourceId::new("home").unwrap();
//! let provider = FakeProvider::new(FakeLibrary::small(source));
//! let options = contract::Options::default();
//! let checks = contract::check(&provider, &options);
//! let report = run_for(std::time::Duration::from_secs(10), checks).expect("no call hangs");
//! report.assert_passed();
//! ```
//! The suite needs no runtime of its own. Run it on the one that the provider needs, with a time
//! limit around it, because it does not notice by itself that a call hangs.

mod catalogue;
mod features;
mod playback;
mod playlists;

use std::fmt;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;

use rove_provider::{ErrorKind, Provider, ProviderError};
use rove_types::{ItemKey, ItemKind, SourceId};

/// What the suite may do and what it cannot find out by itself.
#[derive(Clone, Debug)]
pub struct Options {
    /// Lets the suite change favourites, ratings, playlists and the stored queue, and report one
    /// play. It puts back what it can, but use an account that is made for tests.
    pub writes: bool,
    /// The number of items asked for in one batch. Small, so that a scan has several.
    pub batch: u32,
    /// A scan with more batches than this never ends, as far as the suite is concerned.
    pub max_batches: usize,
    /// A body longer than this never ends.
    pub max_body: u64,
    /// Texts that no error may contain, such as the password, host and user name of the test.
    pub canaries: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            writes: true,
            batch: 5,
            max_batches: 10_000,
            max_body: 256 * 1024 * 1024,
            canaries: Vec::new(),
        }
    }
}

/// A rule of the contract that the provider broke.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// The part of the contract, for example `changes` or `playlists`.
    pub part: &'static str,
    pub what: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.part, self.what)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub violations: Vec<Violation>,
    /// Parts that were not checked, and why. Read them, so that a gap is not taken for a pass.
    pub skipped: Vec<Violation>,
}

impl Report {
    /// Panics with every broken rule.
    pub fn assert_passed(&self) {
        let list: Vec<_> = self.violations.iter().map(ToString::to_string).collect();
        assert!(list.is_empty(), "broken rules:\n{}", list.join("\n"));
    }
}

/// Runs every check that the provider's features allow.
pub async fn check(provider: &dyn Provider, options: &Options) -> Report {
    let mut suite = Suite {
        provider,
        options,
        source: provider.descriptor().source.clone(),
        report: Report::default(),
    };
    suite.identity().await;
    let found = suite.catalogue().await;
    suite.playback(&found).await;
    suite.features(&found).await;
    suite.cancellation().await;
    suite.report
}

/// What the first full scan found.
#[derive(Default)]
struct Found {
    items: Vec<rove_types::Item>,
}

impl Found {
    fn keys(&self, kind: ItemKind) -> impl Iterator<Item = &ItemKey> {
        let keys = self.items.iter().map(rove_types::Item::key);
        keys.filter(move |key| key.kind == kind)
    }

    fn first(&self, kind: ItemKind) -> Option<&ItemKey> {
        self.keys(kind).next()
    }
}

struct Suite<'a> {
    provider: &'a dyn Provider,
    options: &'a Options,
    source: SourceId,
    report: Report,
}

impl Suite<'_> {
    fn broken(&mut self, part: &'static str, what: impl Into<String>) {
        let what = what.into();
        self.report.violations.push(Violation { part, what });
    }

    fn skip(&mut self, part: &'static str, what: impl Into<String>) {
        let what = what.into();
        self.report.skipped.push(Violation { part, what });
    }

    fn require(&mut self, holds: bool, part: &'static str, what: &str) {
        if !holds {
            self.broken(part, what);
        }
    }

    /// Records a failure of a call that should have worked.
    fn succeeded<T>(
        &mut self,
        part: &'static str,
        call: &str,
        result: Result<T, ProviderError>,
    ) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.check_error(part, &error);
                self.broken(part, format!("{call} failed: {}", error.kind));
                None
            }
        }
    }

    /// Records it when a call did not fail in the expected way.
    fn failed<T>(
        &mut self,
        part: &'static str,
        call: &str,
        expected: ErrorKind,
        result: Result<T, ProviderError>,
    ) {
        match result {
            Ok(_) => self.broken(part, format!("{call} succeeded, expected: {expected}")),
            Err(error) => {
                self.check_error(part, &error);
                if error.kind != expected {
                    let kind = error.kind;
                    self.broken(part, format!("{call} gave: {kind}, expected: {expected}"));
                }
            }
        }
    }

    fn check_error(&mut self, part: &'static str, error: &ProviderError) {
        let shown = format!("{error} {error:?}");
        let leaked = |canary: &String| !canary.is_empty() && shown.contains(canary.as_str());
        if self.options.canaries.iter().any(leaked) {
            // Without the text, so that the report does not leak it as well.
            self.broken(part, "an error contains a private text");
        }
    }

    /// The same remote id in a source that does not exist here.
    fn foreign(&self, key: &ItemKey) -> ItemKey {
        let other = SourceId::from_random_bytes(*b"another source!!");
        ItemKey::new(other, key.kind, key.remote_id.clone())
    }

    fn missing(&self, kind: ItemKind) -> ItemKey {
        ItemKey::new(self.source.clone(), kind, "rove-testkit-no-such-item")
    }

    fn check_key(&mut self, part: &'static str, key: &ItemKey, kind: ItemKind) {
        self.require(
            key.source == self.source,
            part,
            "a key names another source",
        );
        self.require(key.kind == kind, part, "a key has the wrong kind");
    }

    async fn identity(&mut self) {
        const PART: &str = "identity";
        let provider = self.provider;
        self.require(
            !provider.descriptor().kind.is_empty(),
            PART,
            "the provider type is empty",
        );
        let before = provider.descriptor().clone();
        if let Some(found) = self.succeeded(PART, "probe", provider.probe().await) {
            let nameless = found.extensions.iter().any(|found| found.name.is_empty());
            self.require(!nameless, PART, "an extension has no name");
        }
        self.require(
            *provider.descriptor() == before,
            PART,
            "a probe changed the descriptor",
        );
        let again = provider.probe().await;
        self.succeeded(PART, "a second probe", again);
    }

    /// Dropping a future at any point must leave the provider usable.
    async fn cancellation(&mut self) {
        const PART: &str = "cancellation";
        let provider = self.provider;
        drop(provider.probe());
        drop_after_one_poll(provider.probe()).await;
        drop(provider.catalogue().changes(None, 1));
        drop_after_one_poll(provider.catalogue().changes(None, 1)).await;
        let probe = provider.probe().await;
        self.succeeded(PART, "a probe after dropped calls", probe);
        let batch = provider.catalogue().changes(None, 1).await;
        self.succeeded(PART, "a scan after dropped calls", batch);
    }
}

async fn drop_after_one_poll(future: impl Future) {
    let mut future = pin!(future);
    poll_fn(|context| {
        // The answer does not matter, only that the call began.
        let _ = future.as_mut().poll(context);
        Poll::Ready(())
    })
    .await;
}
