use rove_types::{ConfigError, RoveError, StorageErrorKind};
use rusqlite::ErrorCode;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// The path is left out, because it can hold a user name.
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("the database has schema version {found}, but this build knows only {supported}")]
    NewerSchema { found: i64, supported: i64 },
    #[error("the file is a database, but not one of Rove's")]
    NotRove,
    #[error("this file system does not support write-ahead logging")]
    NoWal,
    #[error("migration {version} left broken references")]
    BrokenReferences { version: i64 },
    /// The write itself was fine, but the transaction it shared was lost. Nothing was stored.
    #[error("the shared transaction failed: {0}")]
    BatchLost(rusqlite::ffi::Error),
    #[error("no reader became free in time")]
    ReadersBusy,
    #[error("the database is closed")]
    Closed,
    #[error("a write job may not start another write and wait for it")]
    NestedWrite,
    #[error("a write job panicked and was rolled back")]
    JobPanicked,
    #[error("invalid {0}")]
    Invalid(&'static str),
    #[error("{0} was not found")]
    NotFound(&'static str),
    #[error(transparent)]
    Config(#[from] ConfigError),
}

impl From<DbError> for RoveError {
    fn from(error: DbError) -> Self {
        let kind = match &error {
            DbError::Config(inner) => return Self::Config(*inner),
            DbError::Invalid(what) => return Self::InvalidInput { what },
            DbError::NotFound(what) => return Self::NotFound { what },
            DbError::Sqlite(inner) => storage_kind(inner.sqlite_error_code()),
            DbError::BatchLost(inner) => storage_kind(Some(inner.code)),
            DbError::Io(inner) if inner.kind() == std::io::ErrorKind::StorageFull => {
                StorageErrorKind::Full
            }
            DbError::Io(_) | DbError::NoWal => StorageErrorKind::Io,
            DbError::NewerSchema { .. } => StorageErrorKind::NewerSchema,
            DbError::NotRove => StorageErrorKind::Corrupt,
            DbError::ReadersBusy => StorageErrorKind::Busy,
            DbError::Closed => StorageErrorKind::Closed,
            DbError::BrokenReferences { .. } | DbError::NestedWrite | DbError::JobPanicked => {
                StorageErrorKind::Failed
            }
        };
        // SQLite's messages name tables, columns and paths, so only our own wording passes.
        let detail = match &error {
            DbError::Sqlite(inner) => match inner.sqlite_error() {
                Some(code) => format!("SQLite result code {}", code.extended_code),
                None => "SQLite request failed".to_owned(),
            },
            DbError::Io(inner) => inner.kind().to_string(),
            DbError::BatchLost(inner) => {
                format!(
                    "shared transaction lost, SQLite result code {}",
                    inner.extended_code
                )
            }
            other => other.to_string(),
        };
        Self::Storage { kind, detail }
    }
}

fn storage_kind(code: Option<ErrorCode>) -> StorageErrorKind {
    match code {
        Some(ErrorCode::DiskFull) => StorageErrorKind::Full,
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => StorageErrorKind::Corrupt,
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => StorageErrorKind::Busy,
        Some(
            ErrorCode::CannotOpen
            | ErrorCode::ReadOnly
            | ErrorCode::SystemIoFailure
            | ErrorCode::PermissionDenied,
        ) => StorageErrorKind::Io,
        _ => StorageErrorKind::Failed,
    }
}
