//! Music servers: a source of kind `opensubsonic`.

use std::future::Future;
use std::sync::Arc;

use rove_db::repo::sources::{self, Source};
use rove_library::sync::{self, Synced, Wanted};
use rove_net::ClientConfig;
use rove_provider::{Provider, ProviderError};
use rove_subsonic::{KIND, Login, SubsonicProvider};
use rove_types::{RoveError, Secret, SourceId, StorageErrorKind};
use serde_json::{Value, json};

use crate::lock;
use crate::operations::OpId;
use crate::session::Rove;
use crate::sources::NewSource;

/// A music server and an account on it.
#[derive(Clone, Debug)]
pub struct NewServer {
    /// What the user calls it. If empty, its host name.
    pub name: String,
    /// As a browser would open it. Without `http://` in front, it is reached with HTTPS.
    pub url: String,
    pub user: String,
    pub password: Secret,
}

/// A server that was added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerInfo {
    pub id: SourceId,
    pub name: String,
    pub url: String,
    pub user: String,
}

/// The address and the account of a server, as stored with its source.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    url: String,
    user: String,
}

impl Place {
    fn new(url: &str, user: &str) -> Result<Self, RoveError> {
        let url = url.trim();
        let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
        let rest = rest.trim_end_matches('/');
        let scheme = scheme.to_ascii_lowercase();
        // A login inside the address would end up in the database.
        if !matches!(scheme.as_str(), "http" | "https")
            || rest.is_empty()
            || rest.contains(['@', '?', '#'])
            || rest.contains(char::is_whitespace)
        {
            return Err(RoveError::InvalidInput {
                what: "server address",
            });
        }
        let user = user.trim();
        if user.is_empty() {
            return Err(RoveError::InvalidInput { what: "user name" });
        }
        Ok(Self {
            url: format!("{scheme}://{rest}"),
            user: user.to_owned(),
        })
    }

    fn read(config_json: &str) -> Option<Self> {
        let config: Value = serde_json::from_str(config_json).ok()?;
        let text = |name: &str| Some(config.get(name)?.as_str()?.to_owned());
        Some(Self {
            url: text("url")?,
            user: text("user")?,
        })
    }

    fn config_json(&self) -> String {
        json!({ "url": self.url, "user": self.user }).to_string()
    }

    fn host(&self) -> &str {
        let rest = self
            .url
            .split_once("://")
            .map_or(&*self.url, |(_, rest)| rest);
        rest.split('/').next().unwrap_or(rest)
    }

    fn provider(
        &self,
        source: SourceId,
        password: Secret,
    ) -> Result<SubsonicProvider, ProviderError> {
        let http = ClientConfig::new(source.as_str());
        let login = Login::Password {
            user: self.user.clone(),
            password,
        };
        SubsonicProvider::new(source, &self.url, login, http)
    }
}

/// Takes the source out of the set again, however the run ends.
struct Syncing(Arc<Rove>, SourceId);

impl Drop for Syncing {
    fn drop(&mut self) {
        lock(&self.0.syncing).remove(&self.1);
    }
}

impl Rove {
    /// In the user's order.
    pub fn servers(&self) -> Result<Vec<ServerInfo>, RoveError> {
        let sources = self.sources()?.into_iter();
        Ok(sources
            .filter(|source| source.kind == KIND)
            .filter_map(|source| {
                let place = Place::read(&source.config_json)?;
                Some(ServerInfo {
                    id: source.id,
                    name: source.name,
                    url: place.url,
                    user: place.user,
                })
            })
            .collect())
    }

    /// Signs in to a server and, if that works, adds it. Nothing is stored if it does not. Read its music with
    /// [`sync_source`](Self::sync_source) afterwards. An account that was added before gets the new password
    /// instead. Does not block.
    pub fn add_server(
        self: &Arc<Self>,
        op: OpId,
        new: NewServer,
    ) -> impl Future<Output = Result<SourceId, RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_operation(op, move |_| async move {
            let place = Place::new(&new.url, &new.user)?;
            // The id of the source is made when it is stored. Until then any will do, as it only names the
            // server in the log.
            let trial = SourceId::new("new-server").map_err(|_| RoveError::InvalidInput {
                what: "source name",
            })?;
            let answer = match place.provider(trial.clone(), new.password.clone()) {
                Ok(provider) => provider.probe().await,
                Err(error) => Err(error),
            };
            let found = answer.map_err(|error| error.for_source(trial))?;
            rove.in_background(move |rove| {
                let known = rove.sources()?.into_iter().find(|source| {
                    source.kind == KIND && Place::read(&source.config_json).as_ref() == Some(&place)
                });
                let id = match known {
                    Some(source) => {
                        rove.set_source_credential(&source.id, Some(new.password))?;
                        source.id
                    }
                    None => {
                        let name = match new.name.trim() {
                            "" => place.host(),
                            name => name,
                        };
                        rove.add_source(NewSource {
                            kind: KIND.to_owned(),
                            name: name.to_owned(),
                            config_json: place.config_json(),
                            credential: Some(new.password),
                        })?
                    }
                };
                rove.keep_capabilities(id.clone(), found)?;
                Ok(id)
            })
            .await
        })
    }

    /// Reads what is new in a source's library into ours, or everything if the source cannot tell or that is what is
    /// [`Wanted`]. A run that was cut off goes on where it was. Does not
    /// block, and can take minutes for a large library; [`cancel`](Self::cancel) ends it.
    ///
    /// While a source is being read already, the answer is `Storage` with `Busy`.
    pub fn sync_source(
        self: &Arc<Self>,
        op: OpId,
        id: SourceId,
        wanted: Wanted,
    ) -> impl Future<Output = Result<Synced, RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_operation(op, move |_| async move {
            if !lock(&rove.syncing).insert(id.clone()) {
                return Err(RoveError::Storage {
                    kind: StorageErrorKind::Busy,
                    detail: "this source is being read already".to_owned(),
                });
            }
            let _syncing = Syncing(Arc::clone(&rove), id.clone());
            let turn = rove.turns.of(&id).lock_owned().await;
            let result = rove.read_source(&id, wanted).await;
            drop(turn);
            rove.tell_source(id.clone());
            match &result {
                Ok(synced) => tracing::info!(
                    source = %id,
                    tracks = synced.tracks,
                    albums = synced.albums,
                    artists = synced.artists,
                    playlists = synced.playlists,
                    "source read"
                ),
                Err(error) => {
                    tracing::warn!(source = %id, %error, "a source could not be read");
                    if let RoveError::Source { detail, .. } = error {
                        let detail = detail.clone();
                        // What matters is the error itself.
                        let _ = rove
                            .in_background(move |rove| {
                                Ok(rove.db.write(move |tx| sync::fail(tx, &id, &detail))?)
                            })
                            .await;
                    }
                }
            }
            result
        })
    }

    async fn read_source(
        self: &Arc<Self>,
        id: &SourceId,
        wanted: Wanted,
    ) -> Result<Synced, RoveError> {
        let provider = self.provider_of(id).await?;
        // The user asked for it, so a login that was refused before is tried again.
        let greeted = provider.probe().await;
        greeted.map_err(|error| error.for_source(id.clone()))?;
        let source = id.clone();
        let mut place = self
            .in_background(move |rove| {
                Ok(rove.db.read(|conn| sync::place(conn, &source, wanted))?)
            })
            .await?;
        let mut synced = Synced::default();
        loop {
            let batch = provider.catalogue().changes(place, sync::BATCH).await;
            let batch = batch.map_err(|error| error.for_source(id.clone()))?;
            synced.add(&batch.items);
            let (next, more) = (batch.next.clone(), batch.more);
            let source = id.clone();
            self.in_background(move |rove| {
                let now = rove.now_ms();
                rove.write_library(move |tx| sync::store(tx, &source, &batch, now))
            })
            .await?;
            if !more {
                synced.playlists = self.read_playlists(id, &provider, wanted).await?;
                return Ok(synced);
            }
            place = Some(next);
        }
    }

    /// The provider of a source, made on first use. Making it reads the login, which can wait for the user.
    pub(crate) async fn provider_of(
        self: &Arc<Self>,
        id: &SourceId,
    ) -> Result<Arc<dyn Provider>, RoveError> {
        if let Some(provider) = self.providers.get(id) {
            return Ok(provider);
        }
        let id = id.clone();
        self.in_background(move |rove| rove.make_provider(&id))
            .await
    }

    fn make_provider(&self, id: &SourceId) -> Result<Arc<dyn Provider>, RoveError> {
        let missing = RoveError::NotFound {
            what: "provider of this source",
        };
        let source: Option<Source> = self.db.read(|conn| sources::get(conn, id))?;
        let source = source
            .filter(|source| source.kind == KIND)
            .ok_or(missing.clone())?;
        let place = Place::read(&source.config_json).ok_or(RoveError::InvalidInput {
            what: "server settings",
        })?;
        let reference = source
            .credential_ref
            .ok_or(RoveError::NotFound { what: "login" })?;
        let provider = place
            .provider(id.clone(), self.read_secret(&reference)?)
            .map_err(|error| error.for_source(id.clone()))?;
        // If someone else was faster, theirs is used, so that a source has one connection limit.
        let _ = self.providers.add(Arc::new(provider));
        let now = self.db.read(|conn| sources::get(conn, id))?;
        if now.and_then(|source| source.credential_ref) != Some(reference) {
            // The login was changed meanwhile.
            self.providers.remove(id);
            return self.make_provider(id);
        }
        self.providers.get(id).ok_or(missing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_completed_and_nonsense_is_refused() {
        let url = |text: &str| Place::new(text, " ada ").map(|place| place.url);
        assert_eq!(
            url(" Music.example/nd/ ").unwrap(),
            "https://Music.example/nd"
        );
        assert_eq!(url("HTTP://10.0.0.2:4533").unwrap(), "http://10.0.0.2:4533");
        for bad in [
            "",
            "https://",
            "ftp://music.example",
            "https://ada:pw@music.example",
            "music.example?x=1",
            "my server",
        ] {
            assert!(url(bad).is_err(), "{bad}");
        }
        assert!(Place::new("music.example", " ").is_err());
    }

    #[test]
    fn a_place_survives_being_stored() {
        let place = Place::new("music.example:4533/nd", "ada").unwrap();
        assert_eq!(Place::read(&place.config_json()), Some(place.clone()));
        assert_eq!(place.host(), "music.example:4533");
    }
}
