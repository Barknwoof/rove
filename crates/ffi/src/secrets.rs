//! The platform's keystore, implemented in Kotlin or Swift.

use std::sync::Arc;

use rove_platform::{Persistence, SecretBytes, SecretRef, SecretStore, SecretStoreError};

use crate::records::SecretPersistence;

/// Why the keystore failed. It has no text, so that a client cannot send one with private content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum SecretStoreFailure {
    #[error("unavailable")]
    Unavailable,
    /// Locked, or the user or a policy said no.
    #[error("denied")]
    Denied,
    #[error("corrupt")]
    Corrupt,
    #[error("failed")]
    Other,
}

/// An exception the client did not declare. Its text is dropped, because it could hold anything.
impl From<uniffi::UnexpectedUniFFICallbackError> for SecretStoreFailure {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Other
    }
}

/// Keeps logins outside the database. Implement it on the Android Keystore or the iOS Keychain.
///
/// Called on background threads, possibly several at once. References are 1 to 128 letters, digits,
/// `-`, `_` or `.`. Never log a secret.
#[uniffi::export(with_foreign)]
pub trait PlatformSecretStore: Send + Sync {
    /// Stores a secret, replacing any earlier one.
    fn set(&self, reference: String, secret: Vec<u8>) -> Result<(), SecretStoreFailure>;
    /// Gives nothing if there is no such secret.
    fn get(&self, reference: String) -> Result<Option<Vec<u8>>, SecretStoreFailure>;
    /// Succeeds if there was none.
    fn delete(&self, reference: String) -> Result<(), SecretStoreFailure>;
    /// Asked once, when the core opens.
    fn persistence(&self) -> Result<SecretPersistence, SecretStoreFailure>;
}

pub(crate) struct Adapter {
    store: Arc<dyn PlatformSecretStore>,
    persistence: Persistence,
}

impl Adapter {
    pub(crate) fn new(store: Arc<dyn PlatformSecretStore>) -> Result<Self, SecretStoreFailure> {
        let persistence = match store.persistence()? {
            SecretPersistence::Persistent => Persistence::Persistent,
            SecretPersistence::SessionOnly => Persistence::SessionOnly,
        };
        Ok(Self { store, persistence })
    }
}

impl SecretStore for Adapter {
    fn set(&self, reference: &SecretRef, secret: &SecretBytes) -> Result<(), SecretStoreError> {
        // UniFFI and the client's runtime make copies that Rove cannot wipe.
        let result = self
            .store
            .set(reference.as_str().to_owned(), secret.expose().to_vec());
        result.map_err(SecretStoreError::from)
    }

    fn get(&self, reference: &SecretRef) -> Result<Option<SecretBytes>, SecretStoreError> {
        let found = self.store.get(reference.as_str().to_owned())?;
        Ok(found.map(SecretBytes::new))
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretStoreError> {
        Ok(self.store.delete(reference.as_str().to_owned())?)
    }

    fn persistence(&self) -> Persistence {
        self.persistence
    }
}

impl From<SecretStoreFailure> for SecretStoreError {
    fn from(failure: SecretStoreFailure) -> Self {
        let place = "platform secret store".to_owned();
        match failure {
            SecretStoreFailure::Unavailable => Self::Unavailable(place),
            SecretStoreFailure::Denied => Self::Denied(place),
            SecretStoreFailure::Corrupt => Self::Corrupt(place),
            SecretStoreFailure::Other => Self::Other(place),
        }
    }
}

impl From<SecretStoreFailure> for crate::error::SecretProblem {
    fn from(failure: SecretStoreFailure) -> Self {
        match failure {
            SecretStoreFailure::Unavailable => Self::Unavailable,
            SecretStoreFailure::Denied => Self::Denied,
            SecretStoreFailure::Corrupt => Self::Corrupt,
            SecretStoreFailure::Other => Self::Failed,
        }
    }
}
