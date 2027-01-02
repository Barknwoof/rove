//! Opening and closing the application, its settings, and running work on its runtime.

use std::collections::HashSet;
use std::future::Future;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime};

use rove_db::repo::settings;
use rove_db::{Database, SCHEMA_VERSION};
use rove_platform::{Clock, Paths, SecretStore, SecretStoreError};
use rove_types::{AppConfig, RoveError, SecretErrorKind, SourceId, StorageErrorKind};
use tokio::runtime::{Builder, Handle, Runtime};
use tokio::task::{JoinError, JoinHandle};

use crate::artwork::Covers;
use crate::credentials::error_kind;
use crate::downloads::Downloads;
use crate::events::{Event, EventListener, Events, OperationOutcome};
use crate::gate::Gate;
use crate::online::Online;
use crate::operations::{Cancellation, OpId, Operations, Running};
use crate::providers::ProviderRegistry;
use crate::telling::Turns;
use crate::views::Views;
use crate::{closed, internal, lock};

const DATABASE: &str = "rove.db";
/// The work is waiting for servers and SQLite, not computing.
const WORKERS: usize = 2;
/// Phones give an app about five seconds to finish when it leaves the screen.
const CLOSE_LIMIT: Duration = Duration::from_secs(4);
const LISTENER_LIMIT: Duration = Duration::from_millis(500);

/// What the operating system side gives the core.
pub struct Platform {
    pub paths: Arc<dyn Paths>,
    pub secrets: Arc<dyn SecretStore>,
    /// Why `secrets` is not the store the platform wanted, if so.
    pub secret_fallback: Option<SecretStoreError>,
    pub clock: Arc<dyn Clock>,
}

/// The clock of the standard library.
pub struct SystemClock(Instant);

impl Default for SystemClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }

    fn monotonic(&self) -> Duration {
        self.0.elapsed()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionInfo {
    pub version: &'static str,
    /// The newest database schema this build can open.
    pub schema: i64,
}

/// The running application. There must be only one for a data directory.
///
/// Dropping it cancels operations and finishes queued writes. [`close`](Self::close) also waits for
/// the calls in progress, and reports problems.
pub struct Rove {
    pub(crate) db: Database,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) secret_fallback: Option<SecretErrorKind>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) events: Arc<Events>,
    pub(crate) providers: ProviderRegistry,
    pub(crate) views: Views,
    /// The servers being read, so that no two runs write the same rows.
    pub(crate) syncing: Mutex<HashSet<SourceId>>,
    /// Sources that are being told what the user changed.
    pub(crate) telling: Mutex<HashSet<SourceId>>,
    pub(crate) turns: Turns,
    pub(crate) covers: Covers,
    pub(crate) downloads: Downloads,
    pub(crate) online: Online,
    /// For background work that begins in a call with only a reference.
    pub(crate) me: Weak<Self>,
    config: Mutex<AppConfig>,
    /// Held while settings are written, so that the copy in memory follows the order of the writes.
    config_write: Mutex<()>,
    operations: Arc<Operations>,
    gate: Arc<Gate>,
    pub(crate) handle: Handle,
    /// `None` after closing.
    runtime: Mutex<Option<Runtime>>,
}

impl Rove {
    pub const fn version() -> VersionInfo {
        VersionInfo {
            version: env!("CARGO_PKG_VERSION"),
            schema: SCHEMA_VERSION,
        }
    }

    /// Opens the database in the data directory, or creates it.
    ///
    /// Data written by a newer Rove is refused and left as it is: a newer schema as `Storage` with
    /// `NewerSchema`, newer settings as `Config`.
    pub fn open(platform: Platform) -> Result<Arc<Self>, RoveError> {
        let db = Database::open(&platform.paths.data().join(DATABASE))?;
        let config = db.read(settings::load_config)?;
        let events = Arc::new(Events::start(Arc::clone(&platform.clock))?);
        let runtime = Builder::new_multi_thread()
            .worker_threads(WORKERS)
            .thread_name("rove-core")
            .enable_all()
            .build()
            .map_err(|_| internal("the runtime could not be started"))?;
        let online = Online::new();
        let rove = Arc::new_cyclic(|me| Self {
            db,
            secrets: platform.secrets,
            secret_fallback: platform.secret_fallback.as_ref().map(error_kind),
            clock: platform.clock,
            events,
            providers: ProviderRegistry::default(),
            views: Views::default(),
            syncing: Mutex::default(),
            telling: Mutex::default(),
            turns: Turns::default(),
            covers: Covers::new(platform.paths.cache()),
            downloads: Downloads::new(platform.paths.downloads()),
            online,
            me: Weak::clone(me),
            config: Mutex::new(config),
            config_write: Mutex::default(),
            operations: Arc::default(),
            gate: Arc::default(),
            handle: runtime.handle().clone(),
            runtime: Mutex::new(Some(runtime)),
        });
        let leftovers = rove.leftover_secrets()?;
        if !leftovers.is_empty() {
            // Not waited for, because a keychain may ask the user first.
            drop(rove.run_blocking(move |rove| {
                rove.discard_leftovers(&leftovers);
                Ok(())
            }));
        }
        rove.look_up_online();
        tracing::info!(
            version = Self::version().version,
            schema = SCHEMA_VERSION,
            "session opened"
        );
        Ok(rove)
    }

    /// Replaces the listener. It hears only what happens from now on, so set it before reading what
    /// is shown. The old one can still be in its last call. Does not block.
    pub fn set_event_listener(&self, listener: Option<Arc<dyn EventListener>>) {
        self.events.set_listener(listener);
    }

    /// The settings in use. Does not block.
    pub fn config(&self) -> AppConfig {
        lock(&self.config).clone()
    }

    /// Checks and saves the settings. They are in use only once they are stored.
    pub fn set_config(&self, config: AppConfig) -> Result<(), RoveError> {
        config.validate()?;
        let order = lock(&self.config_write);
        let stored = config.clone();
        self.db
            .write(move |tx| settings::save_config(tx, &stored))?;
        *lock(&self.config) = config;
        self.events.send(Event::ConfigChanged);
        drop(order);
        self.look_up_online();
        Ok(())
    }

    /// Changes one part of the settings, so that a change made meanwhile to another part is not undone.
    pub(crate) fn update_config(
        &self,
        change: impl FnOnce(&mut AppConfig),
    ) -> Result<(), RoveError> {
        let order = lock(&self.config_write);
        let mut config = lock(&self.config).clone();
        change(&mut config);
        config.validate()?;
        let stored = config.clone();
        self.db
            .write(move |tx| settings::save_config(tx, &stored))?;
        *lock(&self.config) = config;
        self.events.send(Event::ConfigChanged);
        drop(order);
        self.look_up_online();
        Ok(())
    }

    pub fn providers(&self) -> &ProviderRegistry {
        &self.providers
    }

    /// Runs a blocking call on the runtime. It starts at once and runs to its end even if the
    /// future is dropped. The future can be awaited on any executor.
    pub fn run_blocking<T: Send + 'static>(
        self: &Arc<Self>,
        call: impl FnOnce(&Self) -> Result<T, RoveError> + Send + 'static,
    ) -> impl Future<Output = Result<T, RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        let task = self.gate.enter().map(|pass| {
            self.handle.spawn_blocking(move || {
                let _pass = pass;
                call(&rove)
            })
        });
        finish(task)
    }

    /// A blocking step of work that already runs on the runtime.
    pub(crate) async fn in_background<T: Send + 'static>(
        self: &Arc<Self>,
        call: impl FnOnce(&Self) -> Result<T, RoveError> + Send + 'static,
    ) -> Result<T, RoveError> {
        let rove = Arc::clone(self);
        finish(Ok(tokio::task::spawn_blocking(move || call(&rove)))).await
    }

    /// Makes an id for one operation. Give it to a call that takes one. Does not block.
    pub fn new_operation(&self) -> OpId {
        self.operations.create()
    }

    /// Ends an operation with [`RoveError::Cancelled`]. Returns false if it is already over or was
    /// never known. Cancelling an id before its use ends that operation at its start. Does not
    /// block.
    pub fn cancel(&self, op: OpId) -> bool {
        self.operations.cancel(op)
    }

    /// Runs cancellable work on the runtime. It starts at once and goes on if the future is
    /// dropped; only [`cancel`](Self::cancel) and closing stop it, by dropping `work`.
    pub fn run_operation<T, F>(
        &self,
        op: OpId,
        work: impl FnOnce(Cancellation) -> F,
    ) -> impl Future<Output = Result<T, RoveError>> + Send + 'static
    where
        T: Send + 'static,
        F: Future<Output = Result<T, RoveError>> + Send + 'static,
    {
        let task = self.gate.enter().and_then(|pass| {
            let mut cancellation = self.operations.begin(op)?;
            let mut running = Running {
                op,
                outcome: OperationOutcome::Failed,
                operations: Arc::clone(&self.operations),
                events: Arc::clone(&self.events),
                _pass: pass,
            };
            let work = work(cancellation.clone());
            Ok(self.handle.spawn(async move {
                let result = tokio::select! {
                    biased;
                    () = cancellation.cancelled() => Err(RoveError::Cancelled),
                    result = work => result,
                };
                running.outcome = match &result {
                    Ok(_) => OperationOutcome::Completed,
                    Err(RoveError::Cancelled) => OperationOutcome::Cancelled,
                    Err(_) => OperationOutcome::Failed,
                };
                drop(running);
                result
            }))
        });
        finish(task)
    }

    /// Refuses new work, cancels operations, lets the calls in progress finish, stores every queued
    /// write, delivers the last events and stops all threads. Closing twice is fine.
    ///
    /// If a call is still running after some seconds, for instance because a keychain waits for the
    /// user, the rest is closed and the answer is `Storage` with `Busy`. Do not call this from work
    /// that runs on the session itself.
    pub fn close(&self) -> Result<(), RoveError> {
        self.shut_down(CLOSE_LIMIT)
    }

    fn shut_down(&self, limit: Duration) -> Result<(), RoveError> {
        let mut runtime = lock(&self.runtime);
        let Some(runtime) = runtime.take() else {
            return Ok(());
        };
        self.gate.close();
        self.operations.cancel_all();
        let unfinished = self.gate.wait_empty(limit);
        let stored = self.db.close();
        self.providers.clear();
        if !self.events.stop(LISTENER_LIMIT) {
            tracing::warn!("the event listener did not return while closing");
        }
        // Never blocks, so this is safe also when the last owner is a task of this runtime.
        runtime.shutdown_background();
        stored?;
        if unfinished > 0 {
            return Err(RoveError::Storage {
                kind: StorageErrorKind::Busy,
                detail: format!("{unfinished} calls were still running"),
            });
        }
        tracing::info!("session closed");
        Ok(())
    }
}

impl Drop for Rove {
    fn drop(&mut self) {
        // Calls hold the session, so none can be running apart from the one that lets go of it now.
        if let Err(error) = self.shut_down(Duration::ZERO)
            && !matches!(
                error,
                RoveError::Storage {
                    kind: StorageErrorKind::Busy,
                    ..
                }
            )
        {
            tracing::error!(%error, "the session did not close cleanly");
        }
    }
}

async fn finish<T>(
    task: Result<JoinHandle<Result<T, RoveError>>, RoveError>,
) -> Result<T, RoveError> {
    task?.await.unwrap_or_else(|error| Err(join_error(&error)))
}

fn join_error(error: &JoinError) -> RoveError {
    if error.is_panic() {
        internal("a call panicked")
    } else {
        closed()
    }
}
