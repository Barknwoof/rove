//! Navidrome and every other server that speaks the Subsonic API.
//!
//! What a server can do is taken from the extensions it advertises (OpenSubsonic), never from its name
//! or version. A server that advertises nothing is treated as a plain Subsonic server.
//!
//! Needs a Tokio runtime, because `rove-net` does. See docs/ARCHITECTURE.md section 5.

mod auth;
mod catalogue;
mod client;
mod cursor;
mod features;
mod lyrics;
mod map;
mod playlists;
mod stream;
mod time;
mod wire;

use std::sync::Arc;

pub use auth::Login;
use client::Client;
use rove_net::ClientConfig;
use rove_provider::{
    Capabilities, Catalogue, Descriptor, ErrorKind, Features, Fut, Locality, Playback, Provider,
    ProviderError,
};
use rove_types::{ItemKey, SourceId};

/// The provider type, as it is stored with a source.
pub const KIND: &str = "opensubsonic";

/// One account on one server.
///
/// It signs in by itself before the first request. Once the server has refused the login, every call
/// fails without asking the server again, until [`Provider::probe`] is called. A changed login needs
/// a new provider.
#[derive(Debug)]
pub struct SubsonicProvider {
    descriptor: Descriptor,
    client: Client,
}

impl SubsonicProvider {
    /// `url` is the address that a browser would open, with a path if the server has one. Nothing
    /// is sent yet.
    pub fn new(
        source: SourceId,
        url: &str,
        login: Login,
        http: ClientConfig,
    ) -> Result<Self, ProviderError> {
        Ok(Self {
            descriptor: Descriptor {
                source,
                kind: Arc::from(KIND),
                locality: Locality::Remote,
            },
            client: Client::new(url, login, http)?,
        })
    }

    fn source(&self) -> &SourceId {
        &self.descriptor.source
    }

    /// Every provider answers a key of another source this way.
    fn check_source(&self, source: &SourceId) -> Result<(), ProviderError> {
        if source == self.source() {
            Ok(())
        } else {
            Err(ErrorKind::NotFound.into())
        }
    }

    fn check_key(&self, key: &ItemKey) -> Result<(), ProviderError> {
        self.check_source(&key.source)
    }
}

impl Provider for SubsonicProvider {
    fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }

    fn probe(&self) -> Fut<'_, Capabilities> {
        Box::pin(self.client.probe())
    }

    fn catalogue(&self) -> &dyn Catalogue {
        self
    }

    fn playback(&self) -> Playback<'_> {
        Playback::Stream(self)
    }

    fn features(&self) -> Features<'_> {
        Features {
            search: Some(self),
            favourites: Some(self),
            ratings: Some(self),
            playlists: Some(self),
            lyrics: Some(self),
            play_reports: Some(self),
            ..Features::default()
        }
    }
}
