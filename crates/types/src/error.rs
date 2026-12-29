//! The error taxonomy every layer above the crates' own error types speaks.
//!
//! No variant carries a secret. Detail text is English, for logs and bug reports; clients choose
//! their own words from the variant.

use std::time::Duration;

use crate::config::ConfigError;
use crate::ids::SourceId;
use crate::secret::Redacted;

/// Why talking to a source failed. Shared by `rove-net` and the provider contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ErrorKind {
    #[error("the source cannot be reached")]
    Offline,
    #[error("the source took too long to answer")]
    Timeout,
    #[error("the secure connection could not be verified")]
    Tls,
    #[error("the source refused the sign-in")]
    AuthRejected,
    #[error("too many failed sign-ins, the source is locked for now")]
    AuthLockedOut,
    #[error("this account may not do that")]
    NotPermitted,
    #[error("the item no longer exists on the source")]
    NotFound,
    #[error("the source asked for fewer requests")]
    RateLimited,
    #[error("the source does not support this")]
    Unsupported,
    #[error("the source sent an answer that makes no sense")]
    BadResponse,
    #[error("the source reported a fault of its own")]
    ServerFault,
    #[error("the request was cancelled")]
    Cancelled,
}

impl ErrorKind {
    /// Whether trying the same request again later can help without the user doing anything.
    ///
    /// `AuthRejected` is never retried, because servers limit failed sign-ins.
    pub const fn is_retryable(self) -> bool {
        matches!(
            self,
            Self::Offline | Self::Timeout | Self::ServerFault | Self::RateLimited
        )
    }
}

/// Why the local database could not do something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, thiserror::Error)]
pub enum StorageErrorKind {
    #[error("the library was written by a newer version of Rove")]
    NewerSchema,
    #[error("the library file is damaged or is not a Rove library")]
    Corrupt,
    #[error("the disk is full")]
    Full,
    #[error("the library file cannot be opened or written")]
    Io,
    #[error("the library is busy")]
    Busy,
    #[error("the library is closed")]
    Closed,
    #[error("the library operation failed")]
    Failed,
}

/// Why the platform's secret store could not do something. The platform's own words are left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SecretErrorKind {
    #[error("there is no secret store")]
    Unavailable,
    #[error("the secret store denied access")]
    Denied,
    #[error("the stored secret is damaged")]
    Corrupt,
    #[error("the secret store failed")]
    Failed,
}

/// The one error type that crosses into `rove-app` and the clients.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RoveError {
    #[error("{kind} ({detail})")]
    Source {
        source_id: SourceId,
        kind: ErrorKind,
        retry_after: Option<Duration>,
        detail: Redacted,
    },
    #[error("{kind} ({detail})")]
    Storage {
        kind: StorageErrorKind,
        detail: String,
    },
    #[error("{kind}")]
    Secrets { kind: SecretErrorKind },
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// The caller passed something that can never work.
    #[error("invalid {what}")]
    InvalidInput { what: &'static str },
    /// Rove itself has no such item. A source that lost an item reports `Source` instead.
    #[error("{what} was not found")]
    NotFound { what: &'static str },
    #[error("cancelled")]
    Cancelled,
    /// A defect in Rove.
    #[error("internal error ({detail})")]
    Internal { detail: Redacted },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_transient_faults_are_retryable() {
        for kind in [
            ErrorKind::Offline,
            ErrorKind::Timeout,
            ErrorKind::ServerFault,
            ErrorKind::RateLimited,
        ] {
            assert!(kind.is_retryable(), "{kind:?}");
        }
        for kind in [
            ErrorKind::AuthRejected,
            ErrorKind::AuthLockedOut,
            ErrorKind::Tls,
            ErrorKind::Unsupported,
            ErrorKind::Cancelled,
        ] {
            assert!(!kind.is_retryable(), "{kind:?}");
        }
    }
}
