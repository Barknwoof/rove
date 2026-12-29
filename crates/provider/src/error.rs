//! What a provider reports when something goes wrong.

use std::time::Duration;

pub use rove_types::ErrorKind;
use rove_types::{Redacted, RoveError, SourceId};

/// A failed provider call.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{kind} ({detail})")]
pub struct ProviderError {
    pub kind: ErrorKind,
    /// How long the server asked Rove to wait.
    pub retry_after: Option<Duration>,
    /// For logs only. The type guarantees that it went through redaction.
    pub detail: Redacted,
}

impl ProviderError {
    /// Scrubs `detail` with [`Redacted::text`]. Do not put bare host names or credentials in it,
    /// because a scrubber cannot recognise those.
    pub fn new(kind: ErrorKind, detail: &str) -> Self {
        Self {
            kind,
            retry_after: None,
            detail: Redacted::text(detail),
        }
    }

    pub fn with_retry_after(mut self, wait: Duration) -> Self {
        self.retry_after = Some(wait);
        self
    }

    /// Adds the source, which a provider does not need to know about itself in every error.
    pub fn for_source(self, source_id: SourceId) -> RoveError {
        match self.kind {
            ErrorKind::Cancelled => RoveError::Cancelled,
            kind => RoveError::Source {
                source_id,
                kind,
                retry_after: self.retry_after,
                detail: self.detail,
            },
        }
    }
}

impl From<ErrorKind> for ProviderError {
    fn from(kind: ErrorKind) -> Self {
        Self {
            kind,
            retry_after: None,
            detail: Redacted::default(),
        }
    }
}
