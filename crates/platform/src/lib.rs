//! What Rove needs from the operating system, as traits.
//!
//! The desktop app, the Android app and the iOS app each implement these. Every trait is object safe and
//! `Send + Sync`, so the core holds `Arc<dyn Trait>` and never names a platform. The one implementation in this crate
//! is [`SessionOnlySecrets`], which behaves the same everywhere.
//!
//! See docs/ARCHITECTURE.md sections 3 and 11.

mod clock;
mod connectivity;
mod media_session;
mod paths;
mod power;
mod secrets;
mod session_secrets;
mod subscription;

pub use clock::Clock;
pub use connectivity::{Connectivity, NetworkState};
pub use media_session::{
    MediaCommand, MediaSession, MediaSessionError, NowPlaying, PlaybackStatus,
};
pub use paths::Paths;
pub use power::{Power, PowerSource, PowerState};
pub use secrets::{
    InvalidSecretRef, Persistence, SecretBytes, SecretRef, SecretStore, SecretStoreError,
};
pub use session_secrets::SessionOnlySecrets;
pub use subscription::{Listener, Subscription};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_trait_is_object_safe_send_and_sync() {
        fn check<T: ?Sized + Send + Sync>() {}
        check::<dyn SecretStore>();
        check::<dyn Connectivity>();
        check::<dyn Power>();
        check::<dyn MediaSession>();
        check::<dyn Paths>();
        check::<dyn Clock>();
    }
}
