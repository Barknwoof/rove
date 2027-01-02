//! What the player can be told, and what it tells.

use rove_audio::{DecodeError, EntryId, OutputError, RateChange, Repeat};

#[derive(Clone, Debug)]
pub enum Command<T> {
    /// Replaces the queue and plays from `start`.
    Play {
        items: Vec<T>,
        start: usize,
    },
    Pause,
    Resume,
    Next,
    /// Restarts the track after its first three seconds, otherwise goes to the one before.
    Previous,
    SeekMs(u64),
    /// Replaces the queue without playing: paused at `position_ms` in the entry at `start`. The device is not
    /// opened until Resume.
    Load {
        items: Vec<T>,
        start: usize,
        position_ms: u64,
    },
    AddNext(Vec<T>),
    AddLast(Vec<T>),
    SetRepeat(Repeat),
    SetShuffle(Option<u64>),
    /// Linear amplitude from 0 to 1. At 1 the samples are not touched.
    SetVolume(f32),
    Stop,
    /// Plays on this device from now on; `None` is the system's default.
    SetDevice(Option<String>),
    SetRateChange(RateChange),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The device has reached this entry.
    Started(EntryId),
    /// This entry is the current one, and nothing of it has been heard yet because playback is paused.
    Loaded(EntryId),
    /// This entry is the current one and is being fetched from its source.
    Loading(EntryId),
    Paused,
    Resumed,
    Stopped,
    /// The queue has played to its end.
    Ended,
    /// This entry cannot be played and is passed over.
    Failed(EntryId, DecodeError),
    /// The device does not run at the file's rate, so what follows is converted.
    Resampling {
        from_hz: u32,
        to_hz: u32,
    },
    /// The device has gone, so playback is paused. Resume opens the default device again.
    DeviceLost,
    /// The device cannot be used, so playback is paused. Resume tries again.
    OutputFailed(OutputError),
    /// The source of this entry does not answer, so playback is paused there. Resume tries again.
    SourceLost(EntryId, DecodeError),
}
