//! Playing what is in the library.
//!
//! A client makes one [`Playback`] with its way to the sound device. So far only files from local folders can be
//! played.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rove_audio::{MediaSource, OutputBackend, OutputError};
use rove_db::repo::browse::{self, AlbumOrder, Page, TrackOrder, TrackRow};
use rove_db::repo::queue::{self, Place, QueueEntry};
use rove_engine::{Command, Engine, Event};
use rove_types::{ItemKey, ItemKind, RoveError, SourceId};

use crate::folders::{LOCAL, root_of};
use crate::session::Rove;
use crate::{internal, lock};

/// One queued track, with what is needed to play and name it.
#[derive(Clone, Debug)]
struct PlayItem {
    /// Where in the queue it was put.
    index: usize,
    source: SourceId,
    remote_id: String,
    path: PathBuf,
    title: String,
    artist: String,
    duration_ms: u64,
}

/// Where a queue comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayFrom {
    /// The list of all songs in this order, starting at this row.
    Songs { order: TrackOrder, row: u32 },
    /// The album at this row of the list of albums in this order, from its first track.
    Albums { order: AlbumOrder, row: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub paused: bool,
}

/// Why something was not heard. It stays until the next request to play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayProblem {
    /// This track could not be played and was passed over.
    Track(String),
    Output(OutputError),
    DeviceLost,
}

#[derive(Default)]
struct State {
    paused: bool,
    problem: Option<PlayProblem>,
}

pub struct Playback {
    rove: Arc<Rove>,
    engine: Engine<PlayItem>,
    state: Arc<Mutex<State>>,
    /// What is stored of the place in the queue, so that it is written only when it changes.
    saved: Mutex<Option<Place>>,
}

impl Playback {
    pub fn new(rove: Arc<Rove>, output: Box<dyn OutputBackend>) -> Result<Self, RoveError> {
        let state = Arc::new(Mutex::new(State::default()));
        let failed = Arc::clone(&state);
        let opener = move |item: &PlayItem| -> std::io::Result<Box<dyn MediaSource>> {
            match File::open(&item.path) {
                Ok(file) => Ok(Box::new(file)),
                Err(error) => {
                    lock(&failed).problem = Some(PlayProblem::Track(item.title.clone()));
                    Err(error)
                }
            }
        };
        let (engine, events) = Engine::start(output, Box::new(opener))
            .map_err(|_| internal("playback could not be started"))?;
        let told = Arc::clone(&state);
        // Ends when the engine does, which drops the sender.
        std::thread::Builder::new()
            .name("rove-playback-events".to_owned())
            .spawn(move || {
                for event in events {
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
                        Event::Started(_) | Event::Loaded(_) | Event::Resampling { .. } => {}
                    }
                }
            })
            .map_err(|_| internal("playback could not be started"))?;
        Ok(Self {
            rove,
            engine,
            state,
            saved: Mutex::default(),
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
        let paused = lock(&self.state).paused;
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
        self.send(Command::SetVolume(volume));
    }

    pub fn now_playing(&self) -> Option<NowPlaying> {
        let item = self.engine.current()?;
        Some(NowPlaying {
            title: item.title,
            artist: item.artist,
            duration_ms: item.duration_ms,
            position_ms: self.engine.position_ms(),
            paused: lock(&self.state).paused,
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

impl PlayItem {
    fn new(index: usize, root: &Path, track: TrackRow) -> Self {
        Self {
            index,
            path: root.join(&*track.key.remote_id),
            source: track.key.source,
            remote_id: track.key.remote_id.to_string(),
            title: track.title,
            artist: track.artist_text,
            duration_ms: track.duration_ms,
        }
    }

    fn stored(&self) -> QueueEntry {
        QueueEntry {
            source: self.source.as_str().to_owned(),
            remote_id: self.remote_id.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
        }
    }
}

impl Rove {
    /// The folder of each local source.
    fn roots(&self) -> Result<HashMap<SourceId, PathBuf>, RoveError> {
        Ok(self
            .sources()?
            .into_iter()
            .filter(|source| source.kind == LOCAL)
            .filter_map(|source| Some((source.id, root_of(&source.config_json)?)))
            .collect())
    }

    /// The stored queue, as far as its tracks are still in the library, with where to be in it.
    fn stored_queue(&self) -> Result<Option<(Vec<PlayItem>, usize, u64)>, RoveError> {
        let roots = self.roots()?;
        let Some((entries, place)) = self.db.read(queue::load)? else {
            return Ok(None);
        };
        // A source id that no longer parses belongs to nothing that could be played.
        let ids: HashMap<&str, &SourceId> = roots.keys().map(|id| (id.as_str(), id)).collect();
        let tracks = self.db.read(|conn| {
            let mut tracks = Vec::new();
            for (at, entry) in entries.iter().enumerate() {
                let Some(source) = ids.get(entry.source.as_str()) else {
                    continue;
                };
                let id = entry.remote_id.as_str();
                let key = ItemKey::new((*source).clone(), ItemKind::Track, id);
                if let Some(track) = browse::track_by_key(conn, &key)? {
                    tracks.push((at, track));
                }
            }
            Ok(tracks)
        })?;
        let mut items = Vec::new();
        let (mut start, mut position_ms) = (0, 0);
        for (at, track) in tracks {
            let Some(root) = roots.get(&track.key.source) else {
                continue;
            };
            if at < place.index {
                start += 1;
            }
            // If the track that was playing is gone, the one after it starts from its beginning.
            if at == place.index {
                position_ms = place.position_ms;
            }
            items.push(PlayItem::new(items.len(), root, track));
        }
        if items.is_empty() {
            return Ok(None);
        }
        let start = start.min(items.len() - 1);
        Ok(Some((items, start, position_ms)))
    }

    /// The tracks of `from` that are in local folders, and where among them to start.
    fn queue_of(&self, from: PlayFrom) -> Result<(Vec<PlayItem>, usize), RoveError> {
        let roots = self.roots()?;
        let (rows, row) = self.db.read(|conn| {
            Ok(match from {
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
                PlayFrom::Songs { order, row } => {
                    let mut all: Vec<TrackRow> = Vec::new();
                    loop {
                        let page = Page {
                            offset: u32::try_from(all.len()).unwrap_or(u32::MAX),
                            limit: browse::MAX_PAGE,
                        };
                        let rows = browse::tracks(conn, order, page)?.rows;
                        if rows.is_empty() {
                            break;
                        }
                        all.extend(rows);
                    }
                    (all, row as usize)
                }
            })
        })?;
        let mut items = Vec::new();
        let mut start = 0;
        for (at, track) in rows.into_iter().enumerate() {
            let Some(root) = roots.get(&track.key.source) else {
                continue;
            };
            if at < row {
                start += 1;
            }
            items.push(PlayItem::new(items.len(), root, track));
        }
        let start = start.min(items.len().saturating_sub(1));
        Ok((items, start))
    }
}
