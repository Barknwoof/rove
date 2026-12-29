use crate::{Listener, Subscription};
use std::path::PathBuf;
use std::time::Duration;

/// What the system shows for the current track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// `None` for a live stream or an unknown length.
    pub duration: Option<Duration>,
    /// A local image file. Never a server address, because those can carry credentials.
    pub artwork: Option<PathBuf>,
}

/// Playback state as the system shows it. The system moves the position forward by itself while playing, so report
/// it only when the state changes or after a seek.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Stopped,
    Playing { position: Duration },
    Paused { position: Duration },
    Buffering { position: Duration },
}

/// A request from a media key, headset, lock screen or notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCommand {
    Play,
    Pause,
    TogglePlayPause,
    Stop,
    Next,
    Previous,
    SeekTo(Duration),
}

/// Why the system media session could not be updated. Playback goes on regardless.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MediaSessionError {
    /// The system has no media session, for example a Linux session without D-Bus.
    #[error("the system media session is not available")]
    Unavailable,
    #[error("the system media session failed: {0}")]
    Other(String),
}

/// The system's media controls: MPRIS, SMTC, Now Playing or an Android media session.
pub trait MediaSession: Send + Sync {
    /// Shows a track, or clears the display with `None`.
    fn set_now_playing(&self, track: Option<&NowPlaying>) -> Result<(), MediaSessionError>;

    /// Shows the playback state.
    fn set_status(&self, status: PlaybackStatus) -> Result<(), MediaSessionError>;

    /// Calls `listener` for each command until the subscription is dropped. Calls can come from any thread, so the
    /// listener must not block.
    fn subscribe(&self, listener: Listener<MediaCommand>) -> Subscription;
}
