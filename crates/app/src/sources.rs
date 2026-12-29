//! Adding, changing, checking and removing sources.

use std::future::Future;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use rove_db::repo::sources::{self, Source};
use rove_provider::Capabilities;
use rove_types::{RoveError, Secret, SourceId};

use crate::credentials::{forget_unused, note_unused};
use crate::events::Event;
use crate::internal;
use crate::operations::OpId;
use crate::session::Rove;

#[derive(Clone, Debug)]
pub struct NewSource {
    /// Provider type, for example `opensubsonic` or `local`.
    pub kind: String,
    pub name: String,
    /// Provider settings as a JSON object. It is stored as it is, so it must not hold a secret.
    pub config_json: String,
    /// Goes to the platform's secret store and nowhere else.
    pub credential: Option<Secret>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceInfo {
    pub id: SourceId,
    pub kind: String,
    pub name: String,
    pub config_json: String,
    pub has_credential: bool,
    pub enabled: bool,
}

/// What became of a login that is no longer needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialCleanup {
    /// There was none.
    None,
    Deleted,
    /// The secret store refused or is not the one that holds it. Rove tries again at each start.
    Pending,
}

impl Rove {
    /// In the user's order.
    pub fn sources(&self) -> Result<Vec<SourceInfo>, RoveError> {
        let info = |source: Source| SourceInfo {
            id: source.id,
            kind: source.kind,
            name: source.name,
            config_json: source.config_json,
            has_credential: source.credential_ref.is_some(),
            enabled: source.enabled,
        };
        Ok(self.db.read(sources::list)?.into_iter().map(info).collect())
    }

    /// Saves a source and its login. Nothing is left behind if either fails.
    pub fn add_source(&self, new: NewSource) -> Result<SourceId, RoveError> {
        if new.kind.is_empty() {
            return Err(RoveError::InvalidInput {
                what: "source kind",
            });
        }
        let credential_ref = match &new.credential {
            Some(secret) => Some(self.keep_secret(secret)?),
            None => None,
        };
        let stored = {
            let credential_ref = credential_ref.clone();
            self.write_library(move |tx| {
                if let Some(reference) = &credential_ref {
                    forget_unused(tx, reference)?;
                }
                let source = Source {
                    id: sources::new_id(tx)?,
                    kind: new.kind,
                    name: new.name,
                    config_json: new.config_json,
                    credential_ref,
                    enabled: true,
                };
                sources::add(tx, &source)?;
                Ok(source.id)
            })
        };
        let id = self.or_discard(stored, credential_ref.as_deref())?;
        tracing::info!(source = %id, "source added");
        self.events.send(Event::SourcesChanged);
        Ok(id)
    }

    /// Replaces the login of a source, or takes it away, and deletes the old one.
    pub fn set_source_credential(
        &self,
        id: &SourceId,
        credential: Option<Secret>,
    ) -> Result<CredentialCleanup, RoveError> {
        let new = match &credential {
            Some(secret) => Some(self.keep_secret(secret)?),
            None => None,
        };
        let stored = {
            let (id, new) = (id.clone(), new.clone());
            self.write_library(move |tx| {
                let source = sources::get(tx, &id)?;
                let mut source = source.ok_or(rove_db::DbError::NotFound("source"))?;
                if let Some(reference) = &new {
                    forget_unused(tx, reference)?;
                }
                let old = std::mem::replace(&mut source.credential_ref, new);
                if let Some(reference) = &old {
                    note_unused(tx, reference)?;
                }
                sources::update(tx, &source)?;
                Ok(old)
            })
        };
        let old = self.or_discard(stored, new.as_deref())?;
        self.events.send(Event::SourcesChanged);
        Ok(self.discard_optional(old))
    }

    /// Removes a source with its catalogue and its login. The listening history stays.
    pub fn remove_source(&self, id: &SourceId) -> Result<CredentialCleanup, RoveError> {
        let removed = id.clone();
        let old = self.write_library(move |tx| {
            let old = sources::get(tx, &removed)?.and_then(|source| source.credential_ref);
            if let Some(reference) = &old {
                note_unused(tx, reference)?;
            }
            sources::remove(tx, &removed)?;
            Ok(old)
        })?;
        self.providers.remove(id);
        tracing::info!(source = %id, "source removed");
        self.events.send(Event::SourcesChanged);
        Ok(self.discard_optional(old))
    }

    /// Asks a source what it supports and stores the answer. It can take as long as the server
    /// does; [`cancel`](Rove::cancel) ends it. Does not block.
    pub fn check_source(
        self: &Arc<Self>,
        op: OpId,
        id: SourceId,
    ) -> impl Future<Output = Result<Capabilities, RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_operation(op, move |_| async move {
            let provider = rove.providers.get(&id).ok_or(RoveError::NotFound {
                what: "provider of this source",
            })?;
            let answer = provider.probe().await;
            let answer = answer.map_err(|error| error.for_source(id.clone()))?;
            let found = answer.clone();
            let now = rove.clock.now().duration_since(UNIX_EPOCH);
            let now = now.map_or(0, |time| {
                i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
            });
            tokio::task::spawn_blocking(move || {
                rove.db
                    .write(move |tx| sources::set_capabilities(tx, &id, &found.extensions, now))
            })
            .await
            .map_err(|_| internal("storing the capabilities failed"))??;
            Ok(answer)
        })
    }

    /// Deletes a new secret again if the source that should use it was not stored.
    fn or_discard<T>(
        &self,
        stored: Result<T, RoveError>,
        new: Option<&str>,
    ) -> Result<T, RoveError> {
        if let (Err(_), Some(reference)) = (&stored, new) {
            self.discard_secret(reference);
        }
        stored
    }

    fn discard_optional(&self, reference: Option<String>) -> CredentialCleanup {
        reference.map_or(CredentialCleanup::None, |reference| {
            self.discard_secret(&reference)
        })
    }
}
