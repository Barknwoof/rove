//! A provider in memory that does what a test tells it.

mod catalogue;
mod features;
mod library;
mod playback;
mod script;

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use rove_provider::{
    Capabilities, Catalogue, Descriptor, Features, Fut, Locality, PlayReport, Playback, PlayingNow,
    Provider, ProviderError, SavedQueue,
};
use rove_types::{Capability, Item, ItemKey, ItemKind};

use crate::clock::VirtualClock;
use catalogue::Run;
pub use library::FakeLibrary;
pub use script::{Call, Fault, Script};

/// Which optional parts the fake has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureSet {
    pub search: bool,
    pub favourites: bool,
    pub ratings: bool,
    pub playlists: bool,
    pub lyrics: bool,
    pub play_reports: bool,
    pub remote_queue: bool,
    pub similarity: bool,
}

impl FeatureSet {
    pub const ALL: Self = Self {
        search: true,
        favourites: true,
        ratings: true,
        playlists: true,
        lyrics: true,
        play_reports: true,
        remote_queue: true,
        similarity: true,
    };
    pub const NONE: Self = Self {
        search: false,
        favourites: false,
        ratings: false,
        playlists: false,
        lyrics: false,
        play_reports: false,
        remote_queue: false,
        similarity: false,
    };
}

struct State {
    library: FakeLibrary,
    /// The items of the library in the order of a scan: artists, albums, tracks.
    items: BTreeMap<(u8, ItemKey), Item>,
    /// Every change so far. Its length is the revision of the library.
    changes: Vec<ItemKey>,
    runs: HashMap<u64, Run>,
    /// Raised to make every cursor unknown.
    epoch: u64,
    plays: Vec<PlayReport>,
    playing: Vec<PlayingNow>,
    queue: Option<SavedQueue>,
    created: u32,
}

/// Holds a [`FakeLibrary`] and follows its [`Script`]. It implements every part of the contract.
///
/// As with a real server, the optional parts appear only after the first successful probe.
pub struct FakeProvider {
    descriptor: Descriptor,
    capabilities: Capabilities,
    features: FeatureSet,
    handoff: bool,
    clock: VirtualClock,
    script: Script,
    probed: AtomicBool,
    state: Mutex<State>,
}

/// The place of a kind in a scan, so that nothing comes before what it refers to.
fn rank(kind: ItemKind) -> u8 {
    match kind {
        ItemKind::Artist => 0,
        ItemKind::Album => 1,
        ItemKind::Track => 2,
        ItemKind::Playlist | ItemKind::Genre => 3,
    }
}

impl FakeProvider {
    /// A remote provider with every feature that streams.
    pub fn new(library: FakeLibrary) -> Self {
        let items = library.items.iter().map(|item| {
            let key = item.key();
            ((rank(key.kind), key.clone()), item.clone())
        });
        Self {
            descriptor: Descriptor {
                source: library.source.clone(),
                kind: "fake".into(),
                locality: Locality::Remote,
            },
            capabilities: Capabilities {
                server: Some("Fake 1.0".to_owned()),
                extensions: vec![Capability {
                    name: "songLyrics".into(),
                    versions: vec![1],
                }],
            },
            features: FeatureSet::ALL,
            handoff: false,
            clock: VirtualClock::new(),
            script: Script::default(),
            probed: AtomicBool::new(false),
            state: Mutex::new(State {
                items: items.collect(),
                library,
                changes: Vec::new(),
                runs: HashMap::new(),
                epoch: 0,
                plays: Vec::new(),
                playing: Vec::new(),
                queue: None,
                created: 0,
            }),
        }
    }

    pub fn with_features(mut self, features: FeatureSet) -> Self {
        self.features = features;
        self
    }

    pub fn with_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    pub fn with_locality(mut self, locality: Locality) -> Self {
        self.descriptor.locality = locality;
        self
    }

    /// Plays through a player of its own instead of giving bytes.
    pub fn with_handoff(mut self) -> Self {
        self.handoff = true;
        self
    }

    /// Shares the time of a test or of another fake.
    pub fn with_clock(mut self, clock: VirtualClock) -> Self {
        self.clock = clock;
        self
    }

    pub fn script(&self) -> &Script {
        &self.script
    }

    pub fn clock(&self) -> &VirtualClock {
        &self.clock
    }

    /// Adds or replaces an item, which the next change run reports.
    pub fn put(&self, item: Item) {
        self.state().put(item);
    }

    /// Removes an item, which the next change run reports.
    pub fn remove(&self, key: &ItemKey) {
        let mut state = self.state();
        if state.items.remove(&(rank(key.kind), key.clone())).is_some() {
            state.changes.push(key.clone());
        }
    }

    /// Makes every cursor given so far unknown, as after a rebuild of a server's database.
    pub fn forget_cursors(&self) {
        let mut state = self.state();
        state.epoch += 1;
        state.runs.clear();
    }

    /// The plays accepted so far.
    pub fn plays(&self) -> Vec<PlayReport> {
        self.state().plays.clone()
    }

    /// Every live status received so far.
    pub fn playing(&self) -> Vec<PlayingNow> {
        self.state().playing.clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A scripted panic never happens while this is held.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Follows the script, then gives the answer. `work` is told whether it should be garbage.
    fn answer<'a, T: Send + 'a>(
        &'a self,
        call: Call,
        work: impl FnOnce(bool) -> Result<T, ProviderError> + Send + 'a,
    ) -> Fut<'a, T> {
        let step = follow(&self.script, &self.clock, call);
        Box::pin(async move {
            let garbage = step.await?;
            work(garbage)
        })
    }
}

/// Carries out the fault of one call. `Ok(true)` asks for garbage.
fn follow(
    script: &Script,
    clock: &VirtualClock,
    call: Call,
) -> impl Future<Output = Result<bool, ProviderError>> + Send + use<> {
    let (fault, alive) = script.begin(call);
    if matches!(fault, Some(Fault::PanicAtOnce)) {
        panic!("scripted panic in {call:?}");
    }
    // Made here, so that the time counts from the call.
    let delay = match &fault {
        Some(Fault::Delay(time)) => Some(clock.sleep(*time)),
        _ => None,
    };
    async move {
        let _alive = alive;
        if let Some(delay) = delay {
            delay.await;
        }
        match fault {
            Some(Fault::Error(error)) => Err(error),
            Some(Fault::Hang) => std::future::pending().await,
            Some(Fault::Panic) => panic!("scripted panic in {call:?}"),
            Some(Fault::Garbage) => Ok(true),
            Some(Fault::Delay(_) | Fault::PanicAtOnce) | None => Ok(false),
        }
    }
}

impl State {
    fn put(&mut self, item: Item) {
        let key = item.key().clone();
        self.changes.push(key.clone());
        self.items.insert((rank(key.kind), key), item);
    }

    fn item(&self, key: &ItemKey) -> Option<&Item> {
        self.items.get(&(rank(key.kind), key.clone()))
    }
}

impl Provider for FakeProvider {
    fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }

    fn probe(&self) -> Fut<'_, Capabilities> {
        self.answer(Call::Probe, |garbage| {
            if garbage {
                let nameless = Capability {
                    name: "".into(),
                    versions: Vec::new(),
                };
                return Ok(Capabilities {
                    server: Some("\u{202e}\0".repeat(10_000)),
                    extensions: vec![nameless; 100],
                });
            }
            self.probed.store(true, Ordering::Release);
            Ok(self.capabilities.clone())
        })
    }

    fn catalogue(&self) -> &dyn Catalogue {
        self
    }

    fn playback(&self) -> Playback<'_> {
        if self.handoff {
            Playback::Handoff(self)
        } else {
            Playback::Stream(self)
        }
    }

    fn features(&self) -> Features<'_> {
        if !self.probed.load(Ordering::Acquire) {
            return Features::default();
        }
        let set = self.features;
        Features {
            search: set.search.then_some(self),
            favourites: set.favourites.then_some(self),
            ratings: set.ratings.then_some(self),
            playlists: set.playlists.then_some(self),
            lyrics: set.lyrics.then_some(self),
            play_reports: set.play_reports.then_some(self),
            remote_queue: set.remote_queue.then_some(self),
            similarity: set.similarity.then_some(self),
        }
    }
}
