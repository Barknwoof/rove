//! What a test told the fake to do, and what the fake was asked.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rove_provider::ProviderError;

/// Every call of the contract that can go wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Call {
    Probe,
    Changes,
    Item,
    Artwork,
    Open,
    /// Reading from an image or a track that is already open.
    Read,
    Search,
    SetFavourite,
    SetRating,
    ListPlaylists,
    PlaylistTracks,
    CreatePlaylist,
    EditPlaylist,
    ReplaceTracks,
    DeletePlaylist,
    Lyrics,
    PlayingNow,
    SubmitPlays,
    LoadQueue,
    SaveQueue,
    SimilarTracks,
    SimilarArtists,
    HandoffPlay,
    HandoffPause,
    HandoffResume,
}

impl Call {
    pub const ALL: [Self; 25] = [
        Self::Probe,
        Self::Changes,
        Self::Item,
        Self::Artwork,
        Self::Open,
        Self::Read,
        Self::Search,
        Self::SetFavourite,
        Self::SetRating,
        Self::ListPlaylists,
        Self::PlaylistTracks,
        Self::CreatePlaylist,
        Self::EditPlaylist,
        Self::ReplaceTracks,
        Self::DeletePlaylist,
        Self::Lyrics,
        Self::PlayingNow,
        Self::SubmitPlays,
        Self::LoadQueue,
        Self::SaveQueue,
        Self::SimilarTracks,
        Self::SimilarArtists,
        Self::HandoffPlay,
        Self::HandoffPause,
        Self::HandoffResume,
    ];
}

/// What happens instead of the right answer.
#[derive(Clone, Debug)]
pub enum Fault {
    Error(ProviderError),
    /// The right answer, after this much time of the fake's [`VirtualClock`](crate::VirtualClock).
    /// The time counts from the call.
    Delay(Duration),
    /// Never answers. The thread stays free.
    Hang,
    /// Panics while the future runs.
    Panic,
    /// Panics before there is a future.
    PanicAtOnce,
    /// Reports success with an answer that breaks the contract. A call without an answer does
    /// nothing and says that it did.
    Garbage,
}

#[derive(Default)]
struct State {
    next: HashMap<Call, VecDeque<Fault>>,
    always: HashMap<Call, Fault>,
    made: HashMap<Call, usize>,
    running: HashMap<Call, usize>,
}

/// Clones share the same script.
#[derive(Clone, Default)]
pub struct Script(Arc<Mutex<State>>);

impl Script {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a fault for one later call. Several are used in the order they were given.
    pub fn next(&self, call: Call, fault: Fault) {
        self.state().next.entry(call).or_default().push_back(fault);
    }

    /// For every call that has no fault from [`next`](Self::next).
    pub fn always(&self, call: Call, fault: Fault) {
        self.state().always.insert(call, fault);
    }

    /// Back to right answers. Calls in progress keep their fault.
    pub fn clear(&self) {
        let mut state = self.state();
        state.next.clear();
        state.always.clear();
    }

    /// How often this was called so far.
    pub fn made(&self, call: Call) -> usize {
        self.state().made.get(&call).copied().unwrap_or(0)
    }

    /// Calls whose future exists. A cancelled call must leave none behind.
    pub fn running(&self, call: Call) -> usize {
        self.state().running.get(&call).copied().unwrap_or(0)
    }

    pub(super) fn begin(&self, call: Call) -> (Option<Fault>, Alive) {
        let mut state = self.state();
        *state.made.entry(call).or_default() += 1;
        *state.running.entry(call).or_default() += 1;
        let next = state.next.get_mut(&call).and_then(VecDeque::pop_front);
        let fault = next.or_else(|| state.always.get(&call).cloned());
        let script = self.clone();
        (fault, Alive { script, call })
    }
}

/// Lives as long as the future of a call.
pub(super) struct Alive {
    script: Script,
    call: Call,
}

impl Drop for Alive {
    fn drop(&mut self) {
        if let Some(running) = self.script.state().running.get_mut(&self.call) {
            *running -= 1;
        }
    }
}
