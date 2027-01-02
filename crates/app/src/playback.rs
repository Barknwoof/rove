//! Playing what is in the library.
//!
//! A client makes one [`Playback`] with its way to the sound device. It plays
//! files from local folders and the stored files of servers.

use std::collections::HashMap;
use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::UNIX_EPOCH;

use rove_audio::{
    Change, DecodeError, Evidence, MediaSource, OutputBackend, OutputError, RateChange, Repeat,
    SampleKind, SignalPath,
};
use rove_db::repo::browse::{self, AlbumOrder, Page, TrackOrder, TrackRow};
use rove_db::repo::queue::{self, Place, QueueEntry};
use rove_db::repo::{playlists, settings};
use rove_engine::{Command, Ended, Engine, Event, Listen, Open, RemoteSource};
use rove_intel::recorder;
use rove_library::pending;
use rove_provider::PlayReport;
use rove_types::{ArtworkRef, ItemKey, ItemKind, RoveError, SourceId};

use crate::session::Rove;
use crate::streaming::{Origin, ServerTrack};
use crate::{internal, lock};

/// One queued track, with what is needed to play and name it.
#[derive(Clone, Debug)]
struct PlayItem {
    /// Where in the queue it was put.
    index: usize,
    source: SourceId,
    remote_id: String,
    /// `None` for a track on a server.
    file: Option<PathBuf>,
    /// Fixed here, so that a play counts for what was heard even if the file is replaced meanwhile.
    identity: i64,
    album_identity: Option<i64>,
    title: String,
    artist: String,
    album: Option<String>,
    /// What it was queued from, for the history.
    context: Option<Arc<str>>,
    duration_ms: u64,
    codec: String,
    sample_rate_hz: Option<u32>,
    bit_depth: Option<u16>,
    artwork: Option<ArtworkRef>,
}

/// The key of the chosen device among the stored settings.
const DEVICE: &str = "output.device";
/// The key of what to do when the sample rate changes. Nothing is stored until the user chooses.
const RATE_CHANGE: &str = "output.rate_change";
const KEEP_STREAM: &str = "keep_stream";
const MATCH_TRACK: &str = "match_track";
/// The key of what happens after the last track. Nothing is stored until the user chooses.
const REPEAT: &str = "queue.repeat";
const REPEAT_OFF: &str = "off";
const REPEAT_ALL: &str = "all";
const REPEAT_ONE: &str = "one";
/// The key of the seed of the shuffle in force. Empty when there is none.
const SHUFFLE: &str = "queue.shuffle";

/// In what order the queue is played.
#[derive(Clone, Copy, Debug, Default)]
struct PlayOrder {
    repeat: Repeat,
    shuffle: Option<u64>,
}

/// What is playing, from the file to the device.
#[derive(Clone, Debug, PartialEq)]
pub struct Signal {
    /// In the file's own words, such as `flac`.
    pub codec: String,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u16>,
    pub device: String,
    pub path: SignalPath,
}

/// Where a queue comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayFrom {
    /// The list of all songs in this order, starting at this row.
    Songs { order: TrackOrder, row: u32 },
    /// The album at this row of the list of albums in this order, from its first track.
    Albums { order: AlbumOrder, row: u32 },
    /// What a search found: these tracks, by their [`TrackRow::id`], starting at this one of them.
    Found { tracks: Vec<i64>, row: u32 },
    /// An album by its [`AlbumRow::id`](crate::AlbumRow::id), starting at this row.
    Album { id: i64, row: u32 },
    /// A playlist by its [`PlaylistRow::id`](crate::PlaylistRow::id), starting at this row.
    Playlist { id: i64, row: u32 },
}

impl PlayFrom {
    /// How the history names it. Stored, so it never changes.
    const fn context(&self) -> &'static str {
        match self {
            Self::Songs { .. } => "songs",
            Self::Albums { .. } | Self::Album { .. } => "album",
            Self::Found { .. } => "search",
            Self::Playlist { .. } => "playlist",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NowPlaying {
    /// The source and its own id of the track, as in the key of a [`TrackRow`].
    pub source: SourceId,
    pub remote_id: String,
    pub title: String,
    pub artist: String,
    pub artwork: Option<ArtworkRef>,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub paused: bool,
    /// Nothing is heard because the server has not sent enough yet. It goes on by itself.
    pub waiting: bool,
}

/// Why something was not heard. It stays until the next request to play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayProblem {
    /// This track could not be played and was passed over.
    Track(String),
    Output(OutputError),
    DeviceLost,
    /// The server does not answer. Playback is paused, and going on tries again.
    ServerAway,
    /// The server answers but refuses this login or cannot be trusted. Playback is paused.
    ServerRefused,
}

#[derive(Default)]
struct State {
    paused: bool,
    problem: Option<PlayProblem>,
}

/// Opens queued tracks for the engine.
struct Opener {
    /// Weak, because the engine must not keep the session open.
    rove: Weak<Rove>,
    runtime: tokio::runtime::Handle,
    state: Arc<Mutex<State>>,
}

fn key_of(item: &PlayItem) -> ItemKey {
    ItemKey::new(
        item.source.clone(),
        ItemKind::Track,
        item.remote_id.as_str(),
    )
}

impl Opener {
    /// In a folder, or downloaded.
    fn file(&self, item: &PlayItem) -> Option<PathBuf> {
        let downloaded = || self.rove.upgrade()?.downloaded(&key_of(item));
        item.file.clone().or_else(downloaded)
    }
}

impl Open<PlayItem> for Opener {
    fn open(&mut self, item: &PlayItem) -> std::io::Result<Box<dyn MediaSource>> {
        let file = self.file(item).ok_or(std::io::ErrorKind::NotFound)?;
        match File::open(file) {
            Ok(file) => Ok(Box::new(file)),
            Err(error) => {
                lock(&self.state).problem = Some(PlayProblem::Track(item.title.clone()));
                Err(error)
            }
        }
    }

    fn remote(&mut self, item: &PlayItem) -> Option<RemoteSource> {
        if self.file(item).is_some() {
            return None;
        }
        let (state, title) = (Arc::clone(&self.state), item.title.clone());
        let track = ServerTrack {
            rove: Weak::clone(&self.rove),
            key: key_of(item),
            unplayable: move || lock(&state).problem = Some(PlayProblem::Track(title.clone())),
        };
        Some(RemoteSource::start(Arc::new(track), &self.runtime))
    }
}

pub struct Playback {
    rove: Arc<Rove>,
    engine: Engine<PlayItem>,
    state: Arc<Mutex<State>>,
    /// What is stored of the place in the queue, so that it is written only when it changes.
    saved: Mutex<Option<Place>>,
    /// Linear amplitude, as last asked for. Stored with the place, not at each step of a slider.
    volume: Mutex<f32>,
    rate_change: Arc<Mutex<RateChange>>,
    order: Arc<Mutex<PlayOrder>>,
    /// Stores what was heard. `None` after closing.
    history: Mutex<Option<JoinHandle<()>>>,
}

impl Playback {
    pub fn new(rove: Arc<Rove>, output: Box<dyn OutputBackend>) -> Result<Self, RoveError> {
        let state = Arc::new(Mutex::new(State::default()));
        let opener = Opener {
            rove: Arc::downgrade(&rove),
            runtime: rove.handle.clone(),
            state: Arc::clone(&state),
        };
        let clock = Arc::clone(&rove.clock);
        let (engine, heard) =
            Engine::start(output, Box::new(opener), Box::new(move || clock.now()))
                .map_err(|_| internal("playback could not be started"))?;
        let recording = Arc::clone(&rove);
        // Its own thread, because a write can wait for a folder being read. Ends when the engine does.
        let history = std::thread::Builder::new()
            .name("rove-history".to_owned())
            .spawn(move || {
                for listen in heard.listens {
                    if let Err(error) = recording.record_play(listen) {
                        tracing::error!(%error, "a play is missing from the history");
                    }
                }
            })
            .map_err(|_| internal("playback could not be started"))?;
        let told = Arc::clone(&state);
        // Ends when the engine does, which drops the sender.
        std::thread::Builder::new()
            .name("rove-playback-events".to_owned())
            .spawn(move || {
                for event in heard.events {
                    let mut state = lock(&told);
                    match event {
                        Event::Paused => state.paused = true,
                        Event::Resumed | Event::Ended | Event::Stopped => state.paused = false,
                        Event::DeviceLost => {
                            state.paused = true;
                            state.problem = Some(PlayProblem::DeviceLost);
                        }
                        Event::OutputFailed(error) => {
                            state.problem = Some(PlayProblem::Output(error));
                        }
                        Event::Failed(_, _) => {
                            if state.problem.is_none() {
                                state.problem = Some(PlayProblem::Track(String::new()));
                            }
                        }
                        Event::SourceLost(_, error) => {
                            state.paused = true;
                            let refused = matches!(
                                error,
                                DecodeError::Read(std::io::ErrorKind::ConnectionRefused)
                            );
                            state.problem = Some(if refused {
                                PlayProblem::ServerRefused
                            } else {
                                PlayProblem::ServerAway
                            });
                        }
                        Event::Started(_)
                        | Event::Loaded(_)
                        | Event::Loading(_)
                        | Event::Resampling { .. } => {}
                    }
                }
            })
            .map_err(|_| internal("playback could not be started"))?;
        let playback = Self {
            volume: Mutex::new(f32::from(rove.config().playback.volume_percent) / 100.0),
            rove,
            engine,
            state,
            saved: Mutex::default(),
            rate_change: Arc::default(),
            order: Arc::default(),
            history: Mutex::new(Some(history)),
        };
        if let Some(device) = playback.output_device()? {
            playback.send(Command::SetDevice(Some(device)));
        }
        playback.send(Command::SetVolume(playback.volume()));
        let stored = playback
            .rove
            .db
            .read(|conn| settings::get(conn, RATE_CHANGE))?;
        if stored.as_deref() == Some(MATCH_TRACK) {
            playback.set_rate_change(RateChange::MatchTrack);
        }
        playback.restore_order()?;
        Ok(playback)
    }

    /// The chosen device. `None` is the system's default.
    pub fn output_device(&self) -> Result<Option<String>, RoveError> {
        let stored = self.rove.db.read(|conn| settings::get(conn, DEVICE))?;
        Ok(stored.filter(|id| !id.is_empty()))
    }

    /// Plays on this device from now on, also after a restart.
    pub fn set_output_device(&self, id: Option<String>) -> Result<(), RoveError> {
        let stored = id.clone().unwrap_or_default();
        self.send(Command::SetDevice(id));
        self.rove
            .db
            .write(move |tx| settings::set(tx, DEVICE, &stored))?;
        Ok(())
    }

    pub fn rate_change(&self) -> RateChange {
        *lock(&self.rate_change)
    }

    /// What to do from now on when the sample rate changes. Does not block;
    /// [`store_rate_change`](Self::store_rate_change) keeps it for the next run.
    pub fn set_rate_change(&self, rate_change: RateChange) {
        *lock(&self.rate_change) = rate_change;
        self.send(Command::SetRateChange(rate_change));
    }

    pub fn store_rate_change(&self) -> Result<(), RoveError> {
        let chosen = Arc::clone(&self.rate_change);
        // Read when it is written, so that the newest choice is stored whatever the order of the calls.
        self.rove.db.write(move |tx| {
            let value = match *lock(&chosen) {
                RateChange::KeepStream => KEEP_STREAM,
                RateChange::MatchTrack => MATCH_TRACK,
            };
            settings::set(tx, RATE_CHANGE, value)
        })?;
        Ok(())
    }

    pub fn repeat(&self) -> Repeat {
        lock(&self.order).repeat
    }

    /// Does not block; [`store_order`](Self::store_order) keeps it for the next run.
    pub fn set_repeat(&self, repeat: Repeat) {
        lock(&self.order).repeat = repeat;
        self.send(Command::SetRepeat(repeat));
    }

    pub fn shuffled(&self) -> bool {
        lock(&self.order).shuffle.is_some()
    }

    /// Plays what follows the current track in a new random order, or in the order of the list again. It also holds
    /// for the next queue. Does not block; [`store_order`](Self::store_order) keeps it for the next run.
    pub fn set_shuffled(&self, shuffled: bool) {
        let seed = shuffled.then(|| self.rove.now_ms().unsigned_abs());
        lock(&self.order).shuffle = seed;
        self.send(Command::SetShuffle(seed));
    }

    pub fn store_order(&self) -> Result<(), RoveError> {
        let chosen = Arc::clone(&self.order);
        // Read when it is written, as in `store_rate_change`.
        self.rove.db.write(move |tx| {
            let order = *lock(&chosen);
            let repeat = match order.repeat {
                Repeat::Off => REPEAT_OFF,
                Repeat::All => REPEAT_ALL,
                Repeat::One => REPEAT_ONE,
            };
            settings::set(tx, REPEAT, repeat)?;
            let seed = order.shuffle.map(|seed| seed.to_string());
            settings::set(tx, SHUFFLE, &seed.unwrap_or_default())
        })?;
        Ok(())
    }

    /// The order of the last run. Before any queue, so that the queue that comes back is in it.
    fn restore_order(&self) -> Result<(), RoveError> {
        let (repeat, shuffle) = self
            .rove
            .db
            .read(|conn| Ok((settings::get(conn, REPEAT)?, settings::get(conn, SHUFFLE)?)))?;
        let order = PlayOrder {
            repeat: match repeat.as_deref() {
                Some(REPEAT_ALL) => Repeat::All,
                Some(REPEAT_ONE) => Repeat::One,
                _ => Repeat::Off,
            },
            shuffle: shuffle.and_then(|seed| seed.parse().ok()),
        };
        *lock(&self.order) = order;
        self.send(Command::SetRepeat(order.repeat));
        self.send(Command::SetShuffle(order.shuffle));
        Ok(())
    }

    pub fn volume(&self) -> f32 {
        *lock(&self.volume)
    }

    /// What is done to the sound, once a device is open.
    pub fn signal(&self) -> Option<Signal> {
        let item = self.engine.current()?;
        let (format, granted) = self.engine.output()?;
        let granted = granted?;
        let mut changes = Vec::new();
        if let Some(from) = item.sample_rate_hz
            && from != format.sample_rate_hz
        {
            changes.push(Change::Resampled {
                from,
                to: format.sample_rate_hz,
            });
        }
        let volume = self.volume();
        if volume < 1.0 {
            changes.push(Change::Volume(volume));
        }
        // A 32-bit float holds 24 bits.
        let holds = match granted.sample {
            SampleKind::Int32 => 32,
            SampleKind::Float32 => 24,
            SampleKind::Int16 => 16,
        };
        if let Some(from) = item.bit_depth.and_then(|bits| u8::try_from(bits).ok())
            && from > holds
        {
            changes.push(Change::BitsReduced { from, to: holds });
        }
        if granted.spread {
            changes.push(Change::Remixed);
        }
        Some(Signal {
            path: SignalPath {
                lossless_source: matches!(item.codec.as_str(), "flac" | "alac" | "pcm"),
                changes,
                output: Evidence::Unknown,
            },
            codec: item.codec,
            sample_rate_hz: item.sample_rate_hz,
            bit_depth: item.bit_depth,
            device: granted.name,
        })
    }

    /// Replaces the queue and plays. It reads the library, so it blocks for a moment.
    pub fn play(&self, from: PlayFrom) -> Result<(), RoveError> {
        let (items, start) = self.rove.queue_of(from)?;
        if items.is_empty() {
            return Err(RoveError::NotFound {
                what: "music to play",
            });
        }
        *lock(&self.state) = State::default();
        let place = Place {
            index: start,
            position_ms: 0,
        };
        let entries: Vec<QueueEntry> = items.iter().map(PlayItem::stored).collect();
        self.send(Command::Play { items, start });
        let now = self.rove.now_ms();
        let mut saved = lock(&self.saved);
        self.rove
            .db
            .write(move |tx| queue::save(tx, &entries, place, now))?;
        *saved = Some(place);
        Ok(())
    }

    /// Brings back the queue of the last run, paused where it was left. It does nothing when there is none, or when
    /// none of its tracks is in the library any more. It reads the library, so it blocks for a moment.
    pub fn restore(&self) -> Result<(), RoveError> {
        if !self.rove.config().playback.restore_queue {
            return Ok(());
        }
        let Some((items, start, position_ms)) = self.rove.stored_queue()? else {
            return Ok(());
        };
        lock(&self.state).paused = true;
        self.send(Command::Load {
            items,
            start,
            position_ms,
        });
        Ok(())
    }

    /// Stores how far playback has come. Call it every few seconds and before closing.
    pub fn save_place(&self) -> Result<(), RoveError> {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "between 0 and 100"
        )]
        let percent = (self.volume() * 100.0).round() as u8;
        if self.rove.config().playback.volume_percent != percent {
            self.rove
                .update_config(|config| config.playback.volume_percent = percent)?;
        }
        let Some(item) = self.engine.current() else {
            return Ok(());
        };
        let place = Place {
            index: item.index,
            position_ms: self.engine.position_ms(),
        };
        let mut saved = lock(&self.saved);
        if *saved != Some(place) {
            let now = self.rove.now_ms();
            self.rove
                .db
                .write(move |tx| queue::save_place(tx, place, now))?;
            *saved = Some(place);
        }
        Ok(())
    }

    pub fn toggle_pause(&self) {
        let mut state = lock(&self.state);
        let paused = state.paused;
        if paused
            && matches!(
                state.problem,
                Some(PlayProblem::ServerAway | PlayProblem::ServerRefused)
            )
        {
            // It is tried again, and told again if it is still so.
            state.problem = None;
        }
        drop(state);
        self.send(if paused {
            Command::Resume
        } else {
            Command::Pause
        });
    }

    /// Ends playback and lets go of the device.
    pub fn stop(&self) {
        self.send(Command::Stop);
    }

    /// Ends playback for good and waits until the last play is in the history. Call it before closing the library.
    /// Dropping does the same.
    pub fn close(&self) {
        self.engine.close();
        let history = lock(&self.history).take();
        if let Some(history) = history {
            let _ = history.join();
        }
    }

    pub fn next(&self) {
        self.send(Command::Next);
    }

    pub fn previous(&self) {
        self.send(Command::Previous);
    }

    pub fn seek_ms(&self, position: u64) {
        self.send(Command::SeekMs(position));
    }

    /// Linear amplitude from 0 to 1.
    pub fn set_volume(&self, volume: f32) {
        let volume = if volume.is_nan() {
            0.0
        } else {
            volume.clamp(0.0, 1.0)
        };
        *lock(&self.volume) = volume;
        self.send(Command::SetVolume(volume));
    }

    pub fn now_playing(&self) -> Option<NowPlaying> {
        let item = self.engine.current()?;
        Some(NowPlaying {
            source: item.source,
            remote_id: item.remote_id,
            title: item.title,
            artist: item.artist,
            artwork: item.artwork,
            duration_ms: item.duration_ms,
            position_ms: self.engine.position_ms(),
            paused: lock(&self.state).paused,
            waiting: self.engine.waiting(),
        })
    }

    pub fn problem(&self) -> Option<PlayProblem> {
        lock(&self.state).problem.clone()
    }

    fn send(&self, command: Command<PlayItem>) {
        if !self.engine.send(command) {
            tracing::error!("playback has stopped working");
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.close();
    }
}

impl PlayItem {
    fn new(index: usize, origin: &Origin, track: TrackRow, context: Option<Arc<str>>) -> Self {
        Self {
            index,
            file: origin.file(&track.key),
            source: track.key.source,
            remote_id: track.key.remote_id.to_string(),
            identity: track.identity,
            album_identity: track.album_identity,
            artwork: track.artwork,
            title: track.title,
            artist: track.artist_text,
            album: track.album_title,
            context,
            duration_ms: track.duration_ms,
            codec: track.codec.unwrap_or_default(),
            sample_rate_hz: track.sample_rate_hz,
            bit_depth: track.bit_depth,
        }
    }

    fn stored(&self) -> QueueEntry {
        QueueEntry {
            source: self.source.as_str().to_owned(),
            remote_id: self.remote_id.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            context: self.context.as_deref().map(str::to_owned),
        }
    }
}

impl Rove {
    /// Puts a track that was heard into the history, unless the listener has turned that off.
    fn record_play(self: &Arc<Self>, listen: Listen<PlayItem>) -> Result<(), RoveError> {
        let history = self.config().history;
        if !history.record_plays {
            return Ok(());
        }
        let item = listen.item;
        let started = listen.started.duration_since(UNIX_EPOCH);
        let play = recorder::Listen {
            track_identity: item.identity,
            album_identity: item.album_identity,
            title: item.title,
            artist: item.artist,
            album: item.album,
            key: Some(ItemKey::new(item.source, ItemKind::Track, item.remote_id)),
            started_ms: started.map_or(0, |time| {
                i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
            }),
            heard_ms: u64::try_from(listen.heard.as_millis()).unwrap_or(u64::MAX),
            duration_ms: item.duration_ms,
            ended: match listen.ended {
                Ended::AtEnd => recorder::Ended::AtEnd,
                Ended::MovedOn => recorder::Ended::MovedOn,
                Ended::Stopped => recorder::Ended::Stopped,
            },
            context: item.context.as_deref().map(str::to_owned),
        };
        let counts = recorder::counts_elsewhere(play.heard_ms, play.duration_ms);
        let key = play.key.clone();
        let report = key.filter(|_| counts && history.report_plays && item.file.is_none());
        let report = report.map(|track| PlayReport {
            track,
            started_ms: play.started_ms,
        });
        let source = report.as_ref().map(|play| play.track.source.clone());
        self.db.write(move |tx| {
            recorder::record(tx, play)?;
            report.map_or(Ok(()), |play| pending::add_play(tx, &play))
        })?;
        self.mixes_changed.notify_one();
        if let Some(source) = source {
            self.tell_source(source);
        }
        Ok(())
    }

    /// How the tracks of each source are reached.
    fn origins(&self) -> Result<HashMap<SourceId, Origin>, RoveError> {
        let sources = self.sources()?.into_iter();
        Ok(sources
            .filter_map(|source| Some((source.id.clone(), Origin::of(&source)?)))
            .collect())
    }

    /// The stored queue, as far as its tracks are still in the library, with where to be in it.
    fn stored_queue(&self) -> Result<Option<(Vec<PlayItem>, usize, u64)>, RoveError> {
        let origins = self.origins()?;
        let Some((entries, place)) = self.db.read(queue::load)? else {
            return Ok(None);
        };
        // A source id that no longer parses belongs to nothing that could be played.
        let ids: HashMap<&str, &SourceId> = origins.keys().map(|id| (id.as_str(), id)).collect();
        let tracks = self.db.read(|conn| {
            let mut tracks = Vec::new();
            for (at, entry) in entries.iter().enumerate() {
                let Some(source) = ids.get(entry.source.as_str()) else {
                    continue;
                };
                let id = entry.remote_id.as_str();
                let key = ItemKey::new((*source).clone(), ItemKind::Track, id);
                if let Some(track) = browse::track_by_key(conn, &key)? {
                    tracks.push((at, track, entry.context.as_deref().map(Arc::from)));
                }
            }
            Ok(tracks)
        })?;
        let mut items = Vec::new();
        let (mut start, mut position_ms) = (0, 0);
        for (at, track, context) in tracks {
            let Some(origin) = origins.get(&track.key.source) else {
                continue;
            };
            if at < place.index {
                start += 1;
            }
            // If the track that was playing is gone, the one after it starts from its beginning.
            if at == place.index {
                position_ms = place.position_ms;
            }
            items.push(PlayItem::new(items.len(), origin, track, context));
        }
        if items.is_empty() {
            return Ok(None);
        }
        let start = start.min(items.len() - 1);
        Ok(Some((items, start, position_ms)))
    }

    /// The tracks of `from` that can be played, and where among them to start.
    fn queue_of(&self, from: PlayFrom) -> Result<(Vec<PlayItem>, usize), RoveError> {
        let origins = self.origins()?;
        let context: Arc<str> = from.context().into();
        let (rows, row) = self.db.read(|conn| {
            Ok(match from {
                PlayFrom::Album { id, row } => (browse::album_tracks(conn, id)?, row as usize),
                PlayFrom::Playlist { id, row } => (playlists::all_tracks(conn, id)?, row as usize),
                PlayFrom::Found { tracks, row } => {
                    let (mut found, mut start) = (Vec::new(), 0);
                    for (at, id) in tracks.into_iter().enumerate() {
                        if at == row as usize {
                            start = found.len();
                        }
                        // One can have gone since the search.
                        found.extend(browse::track(conn, id)?);
                    }
                    (found, start)
                }
                PlayFrom::Albums { order, row } => {
                    let page = Page {
                        offset: row,
                        limit: 1,
                    };
                    let tracks = match browse::albums(conn, order, page)?.rows.first() {
                        Some(album) => browse::album_tracks(conn, album.id)?,
                        None => Vec::new(),
                    };
                    (tracks, 0)
                }
                PlayFrom::Songs { order, row } => (browse::all_tracks(conn, order)?, row as usize),
            })
        })?;
        let mut items = Vec::new();
        let mut start = 0;
        for (at, track) in rows.into_iter().enumerate() {
            let Some(origin) = origins.get(&track.key.source) else {
                continue;
            };
            if at < row {
                start += 1;
            }
            items.push(PlayItem::new(
                items.len(),
                origin,
                track,
                Some(Arc::clone(&context)),
            ));
        }
        let start = start.min(items.len().saturating_sub(1));
        Ok((items, start))
    }
}
