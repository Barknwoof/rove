//! The only place where the desktop program touches the shared core.
//!
//! Apart from [`Core::open`] and [`Core::close`], nothing here blocks: calls return futures that the interface thread
//! awaits with `slint::spawn_local`.

use std::fs::{File, TryLockError};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use rove_app::{
    DeviceInfo, DownloadProgress, Event, EventListener, FolderScan, FolderWatch, Kept, NewServer,
    NowPlaying, OpId, OutputBackend, PageAnswer, Platform, PlayFrom, PlayProblem, Playback,
    PlaylistRow, RateChange, Repeat, Rove, SearchLimits, SearchResults, SecretState, ServerInfo,
    Signal, Synced, SystemClock, ViewId, ViewInfo, ViewKind, Wanted,
};
use rove_output::DesktopOutput;
use rove_platform::Paths;
use rove_types::config::{AppearanceConfig, ConfigError};
use rove_types::{ArtworkRef, ItemKey, Lyrics, RoveError, SourceId, StorageErrorKind};
use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::platform::{DesktopPaths, open_secret_store, start_logging};

/// How long to wait for a start that is still going on when the user closes the window.
const LATE_START: Duration = Duration::from_secs(2);

/// Why the app cannot start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartError {
    /// Another Rove uses the same data.
    AlreadyOpen,
    /// The library or the settings were written by a newer Rove.
    Newer,
    Damaged,
    DiskFull,
    /// A folder or file cannot be created, read or written.
    NoAccess,
    Other,
}

impl From<&RoveError> for StartError {
    fn from(error: &RoveError) -> Self {
        match error {
            RoveError::Storage { kind, .. } => match kind {
                StorageErrorKind::NewerSchema => Self::Newer,
                StorageErrorKind::Corrupt => Self::Damaged,
                StorageErrorKind::Full => Self::DiskFull,
                StorageErrorKind::Io => Self::NoAccess,
                _ => Self::Other,
            },
            RoveError::Config(ConfigError::Newer { .. }) => Self::Newer,
            RoveError::Config(_) => Self::Damaged,
            _ => Self::Other,
        }
    }
}

/// What the user has, for the screens that show no list of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overview {
    pub sources: usize,
    pub tracks: u32,
}

/// Asks the user for a folder. `None` when the dialog was closed without one.
pub type PickFolder = fn() -> Pin<Box<dyn Future<Output = Option<PathBuf>>>>;

/// What of the computer the program uses besides files and the password store. Tests bring their own.
pub struct Devices {
    pub output: Box<dyn OutputBackend>,
    pub pick_folder: PickFolder,
    /// The sound devices to choose from. It can take a moment.
    pub list_devices: fn() -> Vec<DeviceInfo>,
}

fn ask_for_folder() -> Pin<Box<dyn Future<Output = Option<PathBuf>>>> {
    Box::pin(async {
        let chosen = rfd::AsyncFileDialog::new().pick_folder().await;
        chosen.map(|folder| folder.path().to_owned())
    })
}

pub struct Core {
    rove: Arc<Rove>,
    playback: Arc<Playback>,
    watch: Arc<FolderWatch>,
    pick_folder: PickFolder,
    list_devices: fn() -> Vec<DeviceInfo>,
    saving: Arc<Saving>,
    /// Keeps a second Rove away from the same data until this one has closed.
    lock: File,
}

/// The appearance that is not stored yet. Only the newest one matters.
#[derive(Default)]
struct Saving {
    wanted: Mutex<Option<AppearanceConfig>>,
    /// Held while storing, so that an older choice cannot be written after a newer one.
    order: Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// An image comes from a server, so its size is not trusted.
fn decode(bytes: &[u8], side: u32) -> Option<Pixels> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes));
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut picture = reader.with_guessed_format().ok()?.decode().ok()?;
    // A server may send the original instead.
    if picture.width().max(picture.height()) > side {
        picture = picture.thumbnail(side, side);
    }
    let picture = picture.into_rgba8();
    let (width, height) = picture.dimensions();
    Some(Pixels::clone_from_slice(picture.as_raw(), width, height))
}

impl Core {
    /// Opens the library. It can block for as long as the system's keystore does.
    fn open() -> Result<Self, StartError> {
        let paths = DesktopPaths::open().map_err(|error| {
            eprintln!("Rove cannot create its folders: {error}");
            StartError::NoAccess
        })?;
        if let Err(error) = start_logging(paths.logs()) {
            eprintln!("Rove cannot write a log file: {error}");
        }
        let secrets = open_secret_store();
        let platform = Platform {
            paths: Arc::new(paths),
            secrets: secrets.store,
            secret_fallback: secrets.fallback_reason,
            clock: Arc::new(SystemClock::default()),
        };
        let devices = Devices {
            output: Box::new(DesktopOutput::default()),
            pick_folder: ask_for_folder,
            list_devices: rove_output::devices,
        };
        let core = Self::open_with(platform, devices)?;
        // Only the kind, because the store's own message may name an account.
        if let Some(kind) = core.secret_state().fallback {
            tracing::warn!(%kind, "logins last only until Rove closes");
        }
        Ok(core)
    }

    pub fn open_with(platform: Platform, devices: Devices) -> Result<Self, StartError> {
        let file = File::create(platform.paths.data().join("rove.lock")).map_err(|error| {
            tracing::error!(%error, "the data folder cannot be written");
            StartError::NoAccess
        })?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(StartError::AlreadyOpen),
            // Some network file systems have no locks. That must not keep the user out.
            Err(TryLockError::Error(error)) => tracing::warn!(%error, "no lock on the data folder"),
        }
        let rove = Rove::open(platform).map_err(|error| {
            tracing::error!(%error, "the library cannot be opened");
            StartError::from(&error)
        })?;
        let playback = Playback::new(Arc::clone(&rove), devices.output).map_err(|error| {
            tracing::error!(%error, "playback cannot be prepared");
            StartError::Other
        })?;
        // Without it the program starts with nothing queued, which is no reason not to start.
        if let Err(error) = playback.restore() {
            tracing::warn!(%error, "the last queue could not be brought back");
        }
        Ok(Self {
            watch: Arc::new(FolderWatch::new(Arc::clone(&rove))),
            rove,
            playback: Arc::new(playback),
            pick_folder: devices.pick_folder,
            list_devices: devices.list_devices,
            saving: Arc::default(),
            lock: file,
        })
    }

    pub fn version() -> &'static str {
        Rove::version().version
    }

    pub fn appearance(&self) -> AppearanceConfig {
        self.rove.config().appearance
    }

    /// Stores the choice in the background. A newer choice replaces one that is still waiting.
    pub fn save_appearance(
        &self,
        appearance: AppearanceConfig,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        *lock(&self.saving.wanted) = Some(appearance);
        let saving = Arc::clone(&self.saving);
        self.rove.run_blocking(move |rove| saving.store(rove))
    }

    pub fn secret_state(&self) -> SecretState {
        self.rove.secret_state()
    }

    /// Set it before reading what is shown, so that no change is missed. It is called on a thread of the core.
    pub fn listen(&self, listener: impl Fn(Event) + Send + Sync + 'static) {
        struct Listener<F>(F);
        impl<F: Fn(Event) + Send + Sync> EventListener for Listener<F> {
            fn on_event(&self, event: Event) {
                (self.0)(event);
            }
        }
        self.rove
            .set_event_listener(Some(Arc::new(Listener(listener))));
    }

    pub fn overview(&self) -> impl Future<Output = Result<Overview, RoveError>> + 'static {
        self.rove.run_blocking(|rove| {
            let tracks = rove.open_view(ViewKind::Tracks(rove_app::TrackOrder::Title))?;
            rove.close_view(tracks.id);
            Ok(Overview {
                sources: rove.sources()?.len(),
                tracks: tracks.total,
            })
        })
    }

    pub fn open_view(
        &self,
        kind: ViewKind,
    ) -> impl Future<Output = Result<ViewInfo, RoveError>> + 'static {
        self.rove.run_blocking(move |rove| rove.open_view(kind))
    }

    pub fn page(
        &self,
        view: ViewId,
        version: u64,
        offset: u32,
        limit: u32,
    ) -> impl Future<Output = Result<PageAnswer, RoveError>> + 'static {
        self.rove
            .run_blocking(move |rove| rove.page(view, version, offset, limit))
    }

    pub fn close_view(&self, view: ViewId) {
        self.rove.close_view(view);
    }

    pub fn pick_folder(&self) -> Pin<Box<dyn Future<Output = Option<PathBuf>>>> {
        (self.pick_folder)()
    }

    pub fn add_music_folder(
        &self,
        folder: PathBuf,
    ) -> impl Future<Output = Result<FolderScan, RoveError>> + 'static {
        self.rove
            .run_blocking(move |rove| rove.add_music_folder(&folder))
    }

    pub fn rescan_music_folders(
        &self,
    ) -> impl Future<Output = Result<FolderScan, RoveError>> + 'static {
        self.rove.run_blocking(Rove::rescan_music_folders)
    }

    pub fn servers(&self) -> impl Future<Output = Result<Vec<ServerInfo>, RoveError>> + 'static {
        self.rove.run_blocking(Rove::servers)
    }

    /// Signs in and adds the server. Read it with [`sync_source`](Self::sync_source) afterwards.
    pub fn add_server(
        &self,
        new: NewServer,
    ) -> impl Future<Output = Result<ServerInfo, RoveError>> + 'static {
        let added = self.rove.add_server(self.rove.new_operation(), new);
        let rove = Arc::clone(&self.rove);
        async move {
            let id = added.await?;
            let servers = rove.run_blocking(Rove::servers).await?;
            let server = servers.into_iter().find(|server| server.id == id);
            server.ok_or(RoveError::NotFound { what: "server" })
        }
    }

    pub fn new_operation(&self) -> OpId {
        self.rove.new_operation()
    }

    pub fn cancel(&self, op: OpId) {
        self.rove.cancel(op);
    }

    /// Reads what is [`Wanted`] from a server.
    pub fn sync_source(
        &self,
        op: OpId,
        id: SourceId,
        wanted: Wanted,
    ) -> impl Future<Output = Result<Synced, RoveError>> + 'static {
        self.rove.sync_source(op, id, wanted)
    }

    /// Asks the server whether a playlist that is being opened has other songs now.
    pub fn refresh_playlist(
        &self,
        id: i64,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.rove.refresh_playlist(id)
    }

    pub fn set_favourite(
        &self,
        item: ItemKey,
        favourite: bool,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.rove.set_favourite(item, favourite)
    }

    /// A cover, decoded and no larger than `side` in pixels.
    pub fn cover(
        &self,
        artwork: ArtworkRef,
        side: u32,
    ) -> impl Future<Output = Result<Pixels, RoveError>> + 'static {
        let bytes = self.rove.artwork(artwork, side);
        let rove = Arc::clone(&self.rove);
        async move {
            let bytes = bytes.await?;
            let decoded = rove.run_blocking(move |_| {
                decode(&bytes, side).ok_or(RoveError::InvalidInput { what: "cover" })
            });
            decoded.await
        }
    }

    pub fn search(
        &self,
        text: String,
        limits: SearchLimits,
    ) -> impl Future<Output = Result<SearchResults, RoveError>> + 'static {
        self.rove
            .run_blocking(move |rove| rove.search(&text, limits))
    }

    pub fn is_favourite(
        &self,
        item: ItemKey,
    ) -> impl Future<Output = Result<bool, RoveError>> + 'static {
        self.rove.run_blocking(move |rove| rove.is_favourite(&item))
    }

    /// `None` if the source has no playlists.
    pub fn playlists_for(
        &self,
        source: SourceId,
    ) -> impl Future<Output = Result<Option<Vec<PlaylistRow>>, RoveError>> + 'static {
        self.rove
            .run_blocking(move |rove| rove.playlists_for(&source))
    }

    pub fn create_playlist(
        &self,
        name: String,
        public: bool,
        track: ItemKey,
    ) -> impl Future<Output = Result<PlaylistRow, RoveError>> + 'static {
        let source = track.source.clone();
        self.rove.create_playlist(source, name, public, vec![track])
    }

    pub fn add_to_playlist(
        &self,
        id: i64,
        track: ItemKey,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.rove.add_to_playlist(id, vec![track])
    }

    pub fn take_from_playlist(
        &self,
        id: i64,
        row: u32,
        track: ItemKey,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.rove.take_from_playlist(id, row, track)
    }

    pub fn rename_playlist(
        &self,
        id: i64,
        name: String,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.rove.rename_playlist(id, name)
    }

    pub fn set_playlist_public(
        &self,
        id: i64,
        public: bool,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.rove.set_playlist_public(id, public)
    }

    pub fn delete_playlist(
        &self,
        id: i64,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.rove.delete_playlist(id)
    }

    /// How much of it is kept as files.
    pub fn download_progress(
        &self,
        kept: Kept,
    ) -> impl Future<Output = Result<DownloadProgress, RoveError>> + 'static {
        self.rove
            .run_blocking(move |rove| rove.download_progress(kept))
    }

    pub fn download(&self, kept: Kept) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.rove.download(kept)
    }

    pub fn remove_download(
        &self,
        kept: Kept,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.rove.remove_download(kept)
    }

    pub fn lyrics(
        &self,
        track: ItemKey,
    ) -> impl Future<Output = Result<Vec<Lyrics>, RoveError>> + 'static {
        self.rove.lyrics(track)
    }

    pub fn remove_source(
        &self,
        id: SourceId,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.rove
            .run_blocking(move |rove| rove.remove_source(&id).map(|_| ()))
    }

    /// Watches the folders that are not watched yet, so that changes show while the program runs.
    pub fn watch_folders(&self) -> impl Future<Output = Result<(), RoveError>> + 'static {
        let watch = Arc::clone(&self.watch);
        self.rove.run_blocking(move |_| watch.refresh())
    }

    /// Stores how far playback has come, in the background.
    pub fn save_place(&self) -> impl Future<Output = Result<(), RoveError>> + 'static {
        let playback = Arc::clone(&self.playback);
        self.rove.run_blocking(move |_| playback.save_place())
    }

    pub fn play(&self, from: PlayFrom) -> impl Future<Output = Result<(), RoveError>> + 'static {
        let playback = Arc::clone(&self.playback);
        self.rove.run_blocking(move |_| playback.play(from))
    }

    pub fn toggle_pause(&self) {
        self.playback.toggle_pause();
    }

    pub fn next(&self) {
        self.playback.next();
    }

    pub fn previous(&self) {
        self.playback.previous();
    }

    pub fn seek_ms(&self, position: u64) {
        self.playback.seek_ms(position);
    }

    /// The sound devices and the chosen one, read in the background.
    pub fn sound_devices(
        &self,
    ) -> impl Future<Output = Result<(Vec<DeviceInfo>, Option<String>), RoveError>> + 'static {
        let (list, playback) = (self.list_devices, Arc::clone(&self.playback));
        self.rove
            .run_blocking(move |_| Ok((list(), playback.output_device()?)))
    }

    pub fn set_output_device(
        &self,
        id: Option<String>,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        let playback = Arc::clone(&self.playback);
        self.rove
            .run_blocking(move |_| playback.set_output_device(id))
    }

    pub fn rate_change(&self) -> RateChange {
        self.playback.rate_change()
    }

    /// Takes effect at once. The future stores it.
    pub fn set_rate_change(
        &self,
        rate_change: RateChange,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.playback.set_rate_change(rate_change);
        let playback = Arc::clone(&self.playback);
        self.rove
            .run_blocking(move |_| playback.store_rate_change())
    }

    /// Whether servers are told what was played.
    pub fn report_plays(&self) -> bool {
        self.rove.config().history.report_plays
    }

    pub fn set_report_plays(
        &self,
        report: bool,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.rove
            .run_blocking(move |rove| rove.set_report_plays(report))
    }

    pub fn repeat(&self) -> Repeat {
        self.playback.repeat()
    }

    /// Takes effect at once. The future stores it.
    pub fn set_repeat(
        &self,
        repeat: Repeat,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.playback.set_repeat(repeat);
        self.store_order()
    }

    pub fn shuffled(&self) -> bool {
        self.playback.shuffled()
    }

    /// Takes effect at once. The future stores it.
    pub fn set_shuffled(
        &self,
        shuffled: bool,
    ) -> impl Future<Output = Result<(), RoveError>> + 'static {
        self.playback.set_shuffled(shuffled);
        self.store_order()
    }

    fn store_order(&self) -> impl Future<Output = Result<(), RoveError>> + 'static {
        let playback = Arc::clone(&self.playback);
        self.rove.run_blocking(move |_| playback.store_order())
    }

    pub fn volume(&self) -> f32 {
        self.playback.volume()
    }

    pub fn signal(&self) -> Option<Signal> {
        self.playback.signal()
    }

    pub fn set_volume(&self, volume: f32) {
        self.playback.set_volume(volume);
    }

    pub fn now_playing(&self) -> Option<NowPlaying> {
        self.playback.now_playing()
    }

    pub fn play_problem(&self) -> Option<PlayProblem> {
        self.playback.problem()
    }

    /// Stops playing, stores what is still waiting and closes the library.
    pub fn close(&self) {
        if let Err(error) = self.playback.save_place() {
            tracing::error!(%error, "the place in the queue is lost");
        }
        // Before the library, because the track that was playing goes into the history now.
        self.playback.close();
        self.watch.stop();
        if let Err(error) = self.saving.store(&self.rove) {
            tracing::error!(%error, "the last change of the appearance is lost");
        }
        if let Err(error) = self.rove.close() {
            tracing::error!(%error, "the library did not close cleanly");
        }
        // Not left to the drop of `self`, which can come late. If it fails, the end of the process lets go.
        let _ = self.lock.unlock();
    }

    #[cfg(test)]
    pub fn rove(&self) -> &Arc<Rove> {
        &self.rove
    }
}

impl Saving {
    fn store(&self, rove: &Rove) -> Result<(), RoveError> {
        let _order = lock(&self.order);
        let Some(appearance) = lock(&self.wanted).take() else {
            return Ok(());
        };
        let mut config = rove.config();
        if config.appearance == appearance {
            return Ok(());
        }
        config.appearance = appearance;
        rove.set_config(config)
    }
}

/// The library being opened on a thread of its own.
pub struct Startup(Receiver<Result<Core, StartError>>);

impl Startup {
    pub fn begin() -> Self {
        Self::with(Core::open)
    }

    pub fn with(open: impl FnOnce() -> Result<Core, StartError> + Send + 'static) -> Self {
        let (done, opened) = mpsc::channel();
        // If there is no thread or it panics, the sender is dropped, which `wait` reports.
        let _ = thread::Builder::new()
            .name("rove-start".to_owned())
            .spawn(move || {
                if let Err(unwanted) = done.send(open())
                    && let Ok(core) = unwanted.0
                {
                    core.close();
                }
            });
        Self(opened)
    }

    /// `None` when it takes longer.
    pub fn wait(&self, limit: Duration) -> Option<Result<Core, StartError>> {
        match self.0.recv_timeout(limit) {
            Ok(result) => Some(result),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Err(StartError::Other)),
        }
    }

    /// For a window that was closed before the library was open.
    pub fn abandon(self) {
        if let Some(Ok(core)) = self.wait(LATE_START) {
            core.close();
        }
    }
}
