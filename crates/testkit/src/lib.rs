//! Test support for every crate: a provider that does what a test tells it, a clock that a test
//! moves, and one suite of contract tests for all providers. See docs/ARCHITECTURE.md section 13.
//!
//! It is only ever a dev-dependency.

mod clock;
pub mod contract;
mod fake;
mod run;

pub use clock::VirtualClock;
pub use fake::{Call, FakeLibrary, FakeProvider, Fault, FeatureSet, Script};
pub use run::{now, poll_once, run_for};
