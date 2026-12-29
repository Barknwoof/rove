use std::fmt;
use std::str::FromStr;
use zeroize::Zeroizing;

const MAX_REF_LEN: usize = 128;

/// Names one stored secret without revealing anything about it.
///
/// This is the `credential_ref` in the database. It holds 1 to 128 ASCII letters, digits, `-`, `_` or `.`, which
/// every platform store accepts unchanged. Use a random id, not a user name or a server address.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SecretRef(String);

/// The text is not a valid [`SecretRef`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a secret reference must be 1 to 128 ASCII letters, digits, '-', '_' or '.'")]
pub struct InvalidSecretRef;

impl SecretRef {
    pub fn new(text: impl Into<String>) -> Result<Self, InvalidSecretRef> {
        let text = text.into();
        let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
        if text.is_empty() || text.len() > MAX_REF_LEN || !text.bytes().all(allowed) {
            return Err(InvalidSecretRef);
        }
        Ok(Self(text))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for SecretRef {
    type Err = InvalidSecretRef;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::new(text)
    }
}

/// Secret bytes. The memory is overwritten with zeros when the value is dropped, and `Debug` shows no content.
#[derive(Clone)]
pub struct SecretBytes(Zeroizing<Vec<u8>>);

impl SecretBytes {
    /// Takes ownership without a copy, so the caller's buffer is the one that is wiped.
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The content. Do not log it or copy it into memory that is not wiped.
    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for SecretBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self::new(bytes)
    }
}

impl From<String> for SecretBytes {
    fn from(text: String) -> Self {
        Self::new(text.into_bytes())
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretBytes(redacted)")
    }
}

/// Why a secret store operation failed. No variant ever carries secret content.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SecretStoreError {
    /// There is no usable store on this device or in this session. The app may use [`crate::SessionOnlySecrets`] and
    /// must tell the user.
    #[error("no secret store is available: {0}")]
    Unavailable(String),
    /// The store exists but refused: it is locked, or the user or a policy said no.
    #[error("the secret store denied access: {0}")]
    Denied(String),
    /// The stored value or the store itself cannot be read back. The user has to sign in again.
    #[error("the stored secret is damaged: {0}")]
    Corrupt(String),
    #[error("the secret store failed: {0}")]
    Other(String),
}

/// How long a store keeps what it is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Persistence {
    /// Secrets survive a restart.
    Persistent,
    /// Secrets are gone when the app closes. The app must tell the user (TD-015).
    SessionOnly,
}

/// Keeps credentials outside the database.
///
/// Calls can block for a long time, for instance while the system asks the user to unlock a keychain. Never call them
/// on a UI thread, an audio thread or directly in an async task.
pub trait SecretStore: Send + Sync {
    /// Stores `secret`, replacing any earlier value.
    fn set(&self, reference: &SecretRef, secret: &SecretBytes) -> Result<(), SecretStoreError>;

    /// Reads a secret. `Ok(None)` means that nothing is stored under this reference.
    fn get(&self, reference: &SecretRef) -> Result<Option<SecretBytes>, SecretStoreError>;

    /// Removes a secret. Succeeds if there was none.
    fn delete(&self, reference: &SecretRef) -> Result<(), SecretStoreError>;

    /// Whether secrets survive a restart.
    fn persistence(&self) -> Persistence;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_validated() {
        assert_eq!(SecretRef::new("src_01.a-B").unwrap().as_str(), "src_01.a-B");
        assert!(SecretRef::new("a".repeat(128)).is_ok());
        for bad in ["", "has space", "slash/", "nul\0", "\u{e9}"] {
            assert_eq!(bad.parse::<SecretRef>(), Err(InvalidSecretRef), "{bad:?}");
        }
        assert!(SecretRef::new("a".repeat(129)).is_err());
    }

    #[test]
    fn debug_output_hides_the_secret() {
        let secret = SecretBytes::from("canary".to_owned());
        assert_eq!(secret.expose(), b"canary");
        let shown = format!("{secret:?}");
        assert!(
            !shown.contains("canary") && !shown.contains("99"),
            "{shown}"
        );
    }

    #[test]
    fn secret_bytes_wipe_on_drop() {
        // Reading freed memory would be undefined behaviour, so check the guarantee in the type instead.
        fn wipes<T: zeroize::ZeroizeOnDrop>(_: &T) {}
        wipes(&SecretBytes::new(vec![1]).0);
        assert!(std::mem::needs_drop::<SecretBytes>());
    }
}
