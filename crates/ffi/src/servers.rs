//! Music servers: adding them and reading their libraries.

use rove_app::{OpId, Rove, Wanted};
use rove_types::Secret;

use crate::core::{RoveCore, source};
use crate::error::CoreError;

/// There is no `Debug`, because `password` is a secret.
#[derive(uniffi::Record)]
pub struct NewServer {
    /// What the user calls it. If empty, its host name.
    pub name: String,
    /// As a browser would open it. Without `http://` in front, it is reached with HTTPS.
    pub url: String,
    pub user: String,
    /// Goes to the secret store and never comes back.
    pub password: String,
}

impl From<NewServer> for rove_app::NewServer {
    fn from(new: NewServer) -> Self {
        Self {
            name: new.name,
            url: new.url,
            user: new.user,
            password: Secret::new(new.password),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ServerInfo {
    /// The id of its source.
    pub id: String,
    pub name: String,
    pub url: String,
    pub user: String,
}

impl From<rove_app::ServerInfo> for ServerInfo {
    fn from(server: rove_app::ServerInfo) -> Self {
        Self {
            id: server.id.into(),
            name: server.name,
            url: server.url,
            user: server.user,
        }
    }
}

/// How much was read. All zero when the source has no news.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SyncResult {
    pub tracks: u64,
    pub albums: u64,
    pub artists: u64,
    pub playlists: u64,
}

impl From<rove_app::Synced> for SyncResult {
    fn from(synced: rove_app::Synced) -> Self {
        Self {
            tracks: synced.tracks as u64,
            albums: synced.albums as u64,
            artists: synced.artists as u64,
            playlists: synced.playlists as u64,
        }
    }
}

#[uniffi::export]
impl RoveCore {
    /// In the user's order.
    pub async fn servers(&self) -> Result<Vec<ServerInfo>, CoreError> {
        let servers = self.blocking(Rove::servers).await?;
        Ok(servers.into_iter().map(ServerInfo::from).collect())
    }

    /// Signs in to a server and, if that works, adds it and returns the id of its source. Nothing is stored if it does
    /// not work. Call `sync_source` afterwards. An account that was added before gets the new password.
    /// `cancel(op)` ends it.
    pub async fn add_server(&self, op: u64, server: NewServer) -> Result<String, CoreError> {
        let id = self.rove.add_server(OpId(op), server.into()).await?;
        Ok(id.into())
    }

    /// Reads what is new on a server, or its whole library. It can take minutes; `cancel(op)` ends it, and the next
    /// call goes on where it was. Lists fill meanwhile, so listen for `LibraryChanged`. Fails with `Storage` and
    /// `Busy` while the source is being read already.
    pub async fn sync_source(
        &self,
        op: u64,
        source_id: String,
        everything: bool,
    ) -> Result<SyncResult, CoreError> {
        let id = source(&source_id)?;
        let wanted = if everything {
            Wanted::Everything
        } else {
            Wanted::News
        };
        Ok(self.rove.sync_source(OpId(op), id, wanted).await?.into())
    }
}
