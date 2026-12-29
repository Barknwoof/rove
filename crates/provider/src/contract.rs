//! The provider itself: who it is, what it supports and how to reach its parts.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use rove_types::{Capability, SourceId};

use crate::catalogue::Catalogue;
use crate::error::ProviderError;
use crate::features::Features;
use crate::playback::Playback;

/// A boxed future, so that every trait here can be used as `dyn`.
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, ProviderError>> + Send + 'a>>;

/// Whether playback needs the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Locality {
    /// Files on this device. Never waits for a remote source's limits.
    Local,
    Remote,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub source: SourceId,
    /// Stable provider type, for example `opensubsonic` or `local`.
    pub kind: Arc<str>,
    pub locality: Locality,
}

/// The answer to a probe. The caller stores it together with the time it was made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// Server product and version, for display. Never decide behaviour from it.
    pub server: Option<String>,
    /// Named extensions. Empty for a plain Subsonic server.
    pub extensions: Vec<Capability>,
}

impl Capabilities {
    /// True when the server offers `version` of the named extension.
    pub fn supports(&self, name: &str, version: u32) -> bool {
        self.extensions
            .iter()
            .any(|extension| &*extension.name == name && extension.versions.contains(&version))
    }
}

/// One configured source.
pub trait Provider: Send + Sync {
    fn descriptor(&self) -> &Descriptor;

    /// Signs in if needed and asks the server what it supports.
    ///
    /// After this succeeds, [`features`](Self::features) reflects the answer.
    fn probe(&self) -> Fut<'_, Capabilities>;

    fn catalogue(&self) -> &dyn Catalogue;

    fn playback(&self) -> Playback<'_>;

    /// The optional parts available now, without asking the server. Absent means "not supported",
    /// so a client can hide the control.
    fn features(&self) -> Features<'_>;
}
