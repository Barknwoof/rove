//! Desktop implementations of the traits in `rove-platform`.
#![allow(
    dead_code,
    unused_imports,
    reason = "remove when main.rs composes the app and uses these"
)]

mod secrets;

pub use secrets::{KeyringStore, SecretStoreChoice, open_secret_store};
