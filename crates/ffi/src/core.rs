//! The one object a phone app holds.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use rove_app::{OpId, Platform, Rove, SystemClock, ViewId};
use rove_platform::{Paths, SecretStore, SecretStoreError, SessionOnlySecrets};
use rove_types::{ParseIdError, RoveError, Secret, SourceId};
use tokio::sync::oneshot;

use crate::error::{CoreError, StorageProblem};
use crate::events::{CoreEventListener, Forward};
use crate::records::{
    AppConfig, CoreVersion, CredentialCleanup, NewSource, SecretState, SourceCheck, SourceInfo,
};
use crate::rows::{PageAnswer, ViewInfo, ViewKind};
use crate::secrets::{Adapter, PlatformSecretStore};

/// Absolute directories that belong to the app. The core creates them if needed.
#[derive(Clone, Debug, uniffi::Record)]
pub struct AppPaths {
    /// Data that must survive, such as the library.
    pub data: String,
    /// The system may empty it.
    pub cache: String,
    /// Offline music. Leave it out of device backups.
    pub downloads: String,
    pub logs: String,
}

struct Folders {
    data: PathBuf,
    cache: PathBuf,
    downloads: PathBuf,
    logs: PathBuf,
}

impl Folders {
    fn create(paths: AppPaths) -> Result<Self, CoreError> {
        let create = |path: String| {
            let path = PathBuf::from(path);
            if !path.is_absolute() {
                return Err(CoreError::InvalidInput {
                    what: "path, because it is not absolute".to_owned(),
                });
            }
            // The path is left out, because it can hold a user name.
            fs::create_dir_all(&path).map_err(|error| CoreError::Storage {
                problem: StorageProblem::Io,
                detail: error.kind().to_string(),
            })?;
            Ok(path)
        };
        Ok(Self {
            data: create(paths.data)?,
            cache: create(paths.cache)?,
            downloads: create(paths.downloads)?,
            logs: create(paths.logs)?,
        })
    }
}

impl Paths for Folders {
    fn data(&self) -> &Path {
        &self.data
    }

    fn cache(&self) -> &Path {
        &self.cache
    }

    fn downloads(&self) -> &Path {
        &self.downloads
    }

    fn logs(&self) -> &Path {
        &self.logs
    }
}

/// Which core this is, without opening anything.
#[uniffi::export]
pub fn core_version() -> CoreVersion {
    let info = Rove::version();
    CoreVersion {
        version: info.version.to_owned(),
        schema: info.schema,
    }
}

/// The running core. Open one per process and call `shutdown` before the process ends.
///
/// Calls that are not async return at once. Cancelling a Kotlin coroutine or a Swift task does not
/// stop the work behind it; for calls that take an operation id, call `cancel`.
#[derive(uniffi::Object)]
pub struct RoveCore {
    pub(crate) rove: Arc<Rove>,
}

#[uniffi::export]
impl RoveCore {
    /// Opens the library in `paths.data`, or creates it.
    ///
    /// Without a secret store, logins are kept in memory until the app closes, and `secret_state`
    /// says so.
    #[uniffi::constructor]
    pub async fn open(
        paths: AppPaths,
        secrets: Option<Arc<dyn PlatformSecretStore>>,
        listener: Option<Arc<dyn CoreEventListener>>,
    ) -> Result<Arc<Self>, CoreError> {
        // The core's runtime does not exist yet.
        on_thread(move || {
            let platform = platform(paths, secrets)?;
            let rove = Rove::open(platform)?;
            set_listener(&rove, listener);
            Ok(Arc::new(Self { rove }))
        })
        .await
    }

    /// Replaces the listener. It hears what happens from now on, so set it before reading.
    pub fn set_event_listener(&self, listener: Option<Arc<dyn CoreEventListener>>) {
        set_listener(&self.rove, listener);
    }

    /// Cancels operations, stores everything, delivers the last events and stops all threads.
    /// Every later call fails with `Storage` and `Closed`.
    ///
    /// It is not named `close`, because Kotlin objects already have a `close` that only gives the
    /// handle back.
    pub async fn shutdown(&self) -> Result<(), CoreError> {
        let rove = Arc::clone(&self.rove);
        on_thread(move || Ok(rove.close()?)).await
    }

    pub fn config(&self) -> AppConfig {
        self.rove.config().into()
    }

    pub async fn set_config(&self, config: AppConfig) -> Result<(), CoreError> {
        self.blocking(move |rove| rove.set_config(config.into()))
            .await
    }

    pub fn secret_state(&self) -> SecretState {
        self.rove.secret_state().into()
    }

    pub async fn sources(&self) -> Result<Vec<SourceInfo>, CoreError> {
        let sources = self.blocking(Rove::sources).await?;
        Ok(sources.into_iter().map(SourceInfo::from).collect())
    }

    /// Returns the id of the new source.
    pub async fn add_source(&self, source: NewSource) -> Result<String, CoreError> {
        let source = source.into();
        let id = self.blocking(move |rove| rove.add_source(source)).await?;
        Ok(id.into())
    }

    /// Replaces the login of a source, or takes it away.
    pub async fn set_source_credential(
        &self,
        source_id: String,
        credential: Option<String>,
    ) -> Result<CredentialCleanup, CoreError> {
        // First, so that it is wiped also when the id is wrong.
        let credential = credential.map(Secret::new);
        let id = source(&source_id)?;
        let cleanup = self
            .blocking(move |rove| rove.set_source_credential(&id, credential))
            .await?;
        Ok(cleanup.into())
    }

    /// Removes a source with its catalogue and login. The listening history stays.
    pub async fn remove_source(&self, source_id: String) -> Result<CredentialCleanup, CoreError> {
        let id = source(&source_id)?;
        let cleanup = self.blocking(move |rove| rove.remove_source(&id)).await?;
        Ok(cleanup.into())
    }

    /// Asks a source's server what it supports. It can take long; `cancel(op)` ends it.
    pub async fn check_source(&self, op: u64, source_id: String) -> Result<SourceCheck, CoreError> {
        let id = source(&source_id)?;
        Ok(self.rove.check_source(OpId(op), id).await?.into())
    }

    /// Makes an id for one call that takes an operation id.
    pub fn new_operation(&self) -> u64 {
        self.rove.new_operation().0
    }

    /// Ends an operation with `Cancelled`. Returns false if it is already over.
    pub fn cancel(&self, op: u64) -> bool {
        self.rove.cancel(OpId(op))
    }

    /// Call `close_view` when the screen goes away.
    pub async fn open_view(&self, kind: ViewKind) -> Result<ViewInfo, CoreError> {
        let kind = kind.into();
        Ok(self
            .blocking(move |rove| rove.open_view(kind))
            .await?
            .into())
    }

    /// Reads up to `limit` rows, which must be 1 to 200.
    pub async fn page(
        &self,
        view: u64,
        version: u64,
        offset: u32,
        limit: u32,
    ) -> Result<PageAnswer, CoreError> {
        // Converted on the core's thread too, because the caller may be on the UI thread.
        self.blocking(move |rove| {
            let answer = rove.page(ViewId(view), version, offset, limit)?;
            Ok(PageAnswer::from(answer))
        })
        .await
    }

    pub fn close_view(&self, view: u64) {
        self.rove.close_view(ViewId(view));
    }
}

impl RoveCore {
    pub(crate) async fn blocking<T: Send + 'static>(
        &self,
        call: impl FnOnce(&Rove) -> Result<T, RoveError> + Send + 'static,
    ) -> Result<T, CoreError> {
        Ok(self.rove.run_blocking(call).await?)
    }
}

fn platform(
    paths: AppPaths,
    secrets: Option<Arc<dyn PlatformSecretStore>>,
) -> Result<Platform, CoreError> {
    let missing = || SecretStoreError::Unavailable("the app gave no secret store".to_owned());
    let secret_fallback = secrets.is_none().then(missing);
    let secrets: Arc<dyn SecretStore> = match secrets {
        Some(store) => Arc::new(Adapter::new(store).map_err(|failure| CoreError::Secrets {
            problem: failure.into(),
        })?),
        None => Arc::new(SessionOnlySecrets::new()),
    };
    Ok(Platform {
        paths: Arc::new(Folders::create(paths)?),
        secrets,
        secret_fallback,
        clock: Arc::new(SystemClock::default()),
    })
}

fn set_listener(rove: &Rove, listener: Option<Arc<dyn CoreEventListener>>) {
    rove.set_event_listener(listener.map(|listener| Arc::new(Forward(listener)) as _));
}

pub(crate) fn source(text: &str) -> Result<SourceId, CoreError> {
    SourceId::new(text).map_err(|_: ParseIdError| CoreError::InvalidInput {
        what: "source id".to_owned(),
    })
}

/// For the two calls that cannot run on the core's runtime, because it starts or ends with them.
async fn on_thread<T: Send + 'static>(
    call: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    let failed = |detail: &str| CoreError::Internal {
        detail: detail.to_owned(),
    };
    let (sender, answer) = oneshot::channel();
    thread::Builder::new()
        .name("rove-lifecycle".to_owned())
        .spawn(move || {
            // The caller may be gone, in which case the result is dropped here.
            let _ = sender.send(call());
        })
        .map_err(|_| failed("a thread could not be started"))?;
    // A panic drops the sender.
    answer
        .await
        .unwrap_or_else(|_| Err(failed("the call panicked")))
}
