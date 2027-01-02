//! Keeping logins in the platform's secret store, with only a random reference in the database.
//!
//! The store and the database cannot share a transaction. So a reference is noted in the database
//! before the secret is written and until it is deleted. Whatever goes wrong in between, a later
//! start finds the note and deletes the secret.

use rove_db::repo::{settings, sources};
use rove_db::{DbError, WriteTx};
use rove_platform::{Persistence, SecretBytes, SecretRef, SecretStoreError};
use rove_types::{RoveError, Secret, SecretErrorKind};

use crate::session::Rove;
use crate::sources::CredentialCleanup;

/// References of secrets that no source uses, separated by spaces.
const UNUSED: &str = "secrets.unused";

/// What the user must know about where logins are kept (TD-015).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecretState {
    pub persistence: Persistence,
    /// Set when the platform's own store could not be used and a lesser one took its place.
    pub fallback: Option<SecretErrorKind>,
}

pub(crate) fn error_kind(error: &SecretStoreError) -> SecretErrorKind {
    match error {
        SecretStoreError::Unavailable(_) => SecretErrorKind::Unavailable,
        SecretStoreError::Denied(_) => SecretErrorKind::Denied,
        SecretStoreError::Corrupt(_) => SecretErrorKind::Corrupt,
        _ => SecretErrorKind::Failed,
    }
}

/// The store's own message may name an account, so only the kind passes.
fn store_error(error: SecretStoreError) -> RoveError {
    RoveError::Secrets {
        kind: error_kind(&error),
    }
}

fn unused(conn: &rove_db::rusqlite::Connection) -> Result<Vec<String>, DbError> {
    let text = settings::get(conn, UNUSED)?.unwrap_or_default();
    Ok(text.split_whitespace().map(str::to_owned).collect())
}

pub(crate) fn note_unused(tx: &WriteTx<'_>, reference: &str) -> Result<(), DbError> {
    let mut all = unused(tx)?;
    all.push(reference.to_owned());
    settings::set(tx, UNUSED, &all.join(" "))
}

/// Call it in the write that makes a source use the reference, or after deleting the secret.
pub(crate) fn forget_unused(tx: &WriteTx<'_>, reference: &str) -> Result<(), DbError> {
    let mut all = unused(tx)?;
    all.retain(|other| other != reference);
    settings::set(tx, UNUSED, &all.join(" "))
}

impl Rove {
    /// Whether logins survive a restart, and whether this is what the platform wanted. Does not
    /// block.
    pub fn secret_state(&self) -> SecretState {
        SecretState {
            persistence: self.secrets.persistence(),
            fallback: self.secret_fallback,
        }
    }

    /// Writes a secret under a new reference, which counts as unused until a source holds it.
    pub(crate) fn keep_secret(&self, secret: &Secret) -> Result<String, RoveError> {
        let text = self.db.write(|tx| {
            let text = sources::new_id(tx)?.to_string();
            note_unused(tx, &text)?;
            Ok(text)
        })?;
        let reference = parse(&text)?;
        let bytes = SecretBytes::new(secret.expose().as_bytes().to_vec());
        if let Err(error) = self.secrets.set(&reference, &bytes) {
            // It may have been written all the same.
            self.discard_secret(&text);
            return Err(store_error(error));
        }
        Ok(text)
    }

    /// Reads a login back. It blocks, and a keychain may ask the user first.
    pub(crate) fn read_secret(&self, text: &str) -> Result<Secret, RoveError> {
        let bytes = self.secrets.get(&parse(text)?).map_err(store_error)?;
        // A store that forgets its logins at closing no longer has it.
        let bytes = bytes.ok_or(RoveError::NotFound { what: "login" })?;
        let text = std::str::from_utf8(bytes.expose()).map_err(|_| RoveError::Secrets {
            kind: SecretErrorKind::Corrupt,
        })?;
        Ok(Secret::new(text.to_owned()))
    }

    /// Deletes a secret that is noted as unused. If that fails, the note stays for the next start.
    pub(crate) fn discard_secret(&self, text: &str) -> CredentialCleanup {
        let deleted = parse(text).and_then(|reference| {
            // A store that forgets everything says "deleted" also for what lies in the real one.
            let was_here = self.secrets.persistence() == Persistence::Persistent
                || self.secrets.get(&reference).map_err(store_error)?.is_some();
            self.secrets.delete(&reference).map_err(store_error)?;
            Ok(was_here)
        });
        let noted = text.to_owned();
        match deleted {
            Ok(true) => {
                if let Err(error) = self.db.write(move |tx| forget_unused(tx, &noted)) {
                    // The next start deletes it once more, which does no harm.
                    tracing::warn!(%error, "could not clear the note of a deleted login");
                }
                CredentialCleanup::Deleted
            }
            Ok(false) => CredentialCleanup::Pending,
            Err(error) => {
                tracing::warn!(%error, "a login could not be deleted and will be tried again");
                CredentialCleanup::Pending
            }
        }
    }

    /// Deletes what earlier sessions left behind.
    pub(crate) fn discard_leftovers(&self, leftovers: &[String]) {
        for reference in leftovers {
            self.discard_secret(reference);
        }
    }

    /// Read before the session is in use, so that it holds no reference of a call in progress.
    pub(crate) fn leftover_secrets(&self) -> Result<Vec<String>, RoveError> {
        if self.secrets.persistence() == Persistence::SessionOnly {
            return Ok(Vec::new());
        }
        Ok(self.db.read(unused)?)
    }
}

fn parse(text: &str) -> Result<SecretRef, RoveError> {
    SecretRef::new(text).map_err(|_| RoveError::InvalidInput {
        what: "credential reference",
    })
}
