//! Where the bytes of a queued track come from: a file in a local folder, or a server.

use std::path::{Path, PathBuf};
use std::sync::Weak;

use rove_provider::{
    ByteStream, ErrorKind, Fut, Playback, ProviderError, Quality, StreamRequest, StreamStart,
};
use rove_types::{ItemKey, RoveError};

use crate::folders::{LOCAL, root_of};
use crate::session::Rove;
use crate::sources::SourceInfo;

/// How the tracks of a source are reached.
#[derive(Clone, Debug)]
pub(crate) enum Origin {
    Folder(PathBuf),
    Server,
}

impl Origin {
    /// `None` if the source cannot be played from.
    pub fn of(source: &SourceInfo) -> Option<Self> {
        match source.kind.as_str() {
            LOCAL => root_of(&source.config_json).map(Self::Folder),
            rove_subsonic::KIND => Some(Self::Server),
            _ => None,
        }
    }

    pub fn file(&self, key: &ItemKey) -> Option<PathBuf> {
        match self {
            Self::Folder(root) => Some(root.join(Path::new(&*key.remote_id))),
            Self::Server => None,
        }
    }
}

/// The stored file of one track on a server.
pub(crate) struct ServerTrack<F> {
    /// Weak, so that a download does not keep the session open.
    pub rove: Weak<Rove>,
    pub key: ItemKey,
    /// Called when the server cannot give this one track.
    pub unplayable: F,
}

impl<F: Fn() + Send + Sync> ServerTrack<F> {
    async fn stream(&self, start: u64) -> Result<Box<dyn ByteStream>, ProviderError> {
        let rove = self.rove.upgrade().ok_or(ErrorKind::Cancelled)?;
        // Asked for each time, because the login may have been changed.
        let provider = rove.provider_of(&self.key.source).await;
        drop(rove);
        let provider = provider.map_err(|error| match error {
            RoveError::Source { kind, .. } => kind,
            RoveError::NotFound { what: "login" } | RoveError::Secrets { .. } => {
                ErrorKind::AuthRejected
            }
            RoveError::NotFound { .. } => ErrorKind::NotFound,
            _ => ErrorKind::Cancelled,
        })?;
        let Playback::Stream(source) = provider.playback() else {
            return Err(ErrorKind::Unsupported.into());
        };
        let request = StreamRequest {
            start: StreamStart::Byte(start),
            quality: Quality::Original,
        };
        source.open(&self.key, request).await
    }
}

impl<F: Fn() + Send + Sync> rove_engine::Fetch for ServerTrack<F> {
    fn open(&self, start: u64) -> Fut<'_, Box<dyn ByteStream>> {
        Box::pin(async move {
            let stream = self.stream(start).await;
            if let Err(error) = &stream {
                tracing::warn!(source = %self.key.source, %error, "a track could not be fetched");
                if matches!(
                    error.kind,
                    ErrorKind::NotFound
                        | ErrorKind::NotPermitted
                        | ErrorKind::Unsupported
                        | ErrorKind::BadResponse
                ) {
                    (self.unplayable)();
                }
            }
            stream
        })
    }
}
