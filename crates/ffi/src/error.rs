//! One error type for every call. The client chooses its own words from the variant.

use rove_types::{ConfigError, ErrorKind, RoveError, SecretErrorKind, StorageErrorKind};

/// `detail` is redacted English for bug reports, not for display.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    #[error("source: {problem:?} ({detail})")]
    Source {
        source_id: String,
        problem: SourceProblem,
        /// How long the server asked to wait.
        retry_after_ms: Option<u64>,
        detail: String,
    },
    #[error("storage: {problem:?} ({detail})")]
    Storage {
        problem: StorageProblem,
        detail: String,
    },
    #[error("secret store: {problem:?}")]
    Secrets { problem: SecretProblem },
    #[error("settings: {detail}")]
    Settings { detail: String },
    /// The settings were written by a newer Rove.
    #[error("settings of version {found}, only {supported} is known")]
    NewerSettings { found: u32, supported: u32 },
    #[error("invalid {what}")]
    InvalidInput { what: String },
    #[error("{what} was not found")]
    NotFound { what: String },
    #[error("cancelled")]
    Cancelled,
    /// A defect in Rove.
    #[error("internal error ({detail})")]
    Internal { detail: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SourceProblem {
    Offline,
    Timeout,
    Tls,
    AuthRejected,
    AuthLockedOut,
    NotPermitted,
    NotFound,
    RateLimited,
    Unsupported,
    BadResponse,
    ServerFault,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StorageProblem {
    /// The library was written by a newer Rove. It was left as it is.
    NewerSchema,
    Corrupt,
    Full,
    Io,
    Busy,
    Closed,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SecretProblem {
    Unavailable,
    Denied,
    Corrupt,
    Failed,
}

impl From<ErrorKind> for SourceProblem {
    fn from(kind: ErrorKind) -> Self {
        match kind {
            ErrorKind::Offline => Self::Offline,
            ErrorKind::Timeout => Self::Timeout,
            ErrorKind::Tls => Self::Tls,
            ErrorKind::AuthRejected => Self::AuthRejected,
            ErrorKind::AuthLockedOut => Self::AuthLockedOut,
            ErrorKind::NotPermitted => Self::NotPermitted,
            ErrorKind::NotFound => Self::NotFound,
            ErrorKind::RateLimited => Self::RateLimited,
            ErrorKind::Unsupported => Self::Unsupported,
            ErrorKind::BadResponse => Self::BadResponse,
            ErrorKind::ServerFault => Self::ServerFault,
            ErrorKind::Cancelled => Self::Cancelled,
        }
    }
}

impl From<StorageErrorKind> for StorageProblem {
    fn from(kind: StorageErrorKind) -> Self {
        match kind {
            StorageErrorKind::NewerSchema => Self::NewerSchema,
            StorageErrorKind::Corrupt => Self::Corrupt,
            StorageErrorKind::Full => Self::Full,
            StorageErrorKind::Io => Self::Io,
            StorageErrorKind::Busy => Self::Busy,
            StorageErrorKind::Closed => Self::Closed,
            StorageErrorKind::Failed => Self::Failed,
        }
    }
}

impl From<SecretErrorKind> for SecretProblem {
    fn from(kind: SecretErrorKind) -> Self {
        match kind {
            SecretErrorKind::Unavailable => Self::Unavailable,
            SecretErrorKind::Denied => Self::Denied,
            SecretErrorKind::Corrupt => Self::Corrupt,
            SecretErrorKind::Failed => Self::Failed,
        }
    }
}

impl From<RoveError> for CoreError {
    fn from(error: RoveError) -> Self {
        match error {
            RoveError::Source {
                source_id,
                kind,
                retry_after,
                detail,
            } => Self::Source {
                source_id: source_id.into(),
                problem: kind.into(),
                retry_after_ms: retry_after
                    .map(|wait| u64::try_from(wait.as_millis()).unwrap_or(u64::MAX)),
                detail: detail.as_str().to_owned(),
            },
            RoveError::Storage { kind, detail } => Self::Storage {
                problem: kind.into(),
                detail,
            },
            RoveError::Secrets { kind } => Self::Secrets {
                problem: kind.into(),
            },
            RoveError::Config(ConfigError::Newer { found, supported }) => {
                Self::NewerSettings { found, supported }
            }
            RoveError::Config(error) => Self::Settings {
                detail: error.to_string(),
            },
            RoveError::InvalidInput { what } => Self::InvalidInput {
                what: what.to_owned(),
            },
            RoveError::NotFound { what } => Self::NotFound {
                what: what.to_owned(),
            },
            RoveError::Cancelled => Self::Cancelled,
            RoveError::Internal { detail } => Self::Internal {
                detail: detail.as_str().to_owned(),
            },
        }
    }
}
