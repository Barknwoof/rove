//! The event stream, handed to an object of the client.

use std::sync::Arc;

use rove_app::{Event, EventListener};

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CoreEvent {
    /// Lists moved. At most 10 of these arrive per second.
    LibraryChanged {
        tracks: bool,
        albums: bool,
        artists: bool,
        playlists: bool,
    },
    SourcesChanged,
    ConfigChanged,
    OperationFinished {
        op: u64,
        outcome: OperationOutcome,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum OperationOutcome {
    Completed,
    Cancelled,
    Failed,
}

/// Implemented in Kotlin or Swift. Called in order on a background thread of the core.
///
/// Return quickly, hand the event to the UI thread and never wait for that thread. An exception
/// thrown here loses only that event.
#[uniffi::export(with_foreign)]
pub trait CoreEventListener: Send + Sync {
    fn on_event(&self, event: CoreEvent);
}

pub(crate) struct Forward(pub(crate) Arc<dyn CoreEventListener>);

impl EventListener for Forward {
    fn on_event(&self, event: Event) {
        self.0.on_event(event.into());
    }
}

impl From<Event> for CoreEvent {
    fn from(event: Event) -> Self {
        match event {
            Event::Library(change) => Self::LibraryChanged {
                tracks: change.tracks,
                albums: change.albums,
                artists: change.artists,
                playlists: change.playlists,
            },
            Event::SourcesChanged => Self::SourcesChanged,
            Event::ConfigChanged => Self::ConfigChanged,
            Event::OperationFinished { op, outcome } => Self::OperationFinished {
                op: op.0,
                outcome: match outcome {
                    rove_app::OperationOutcome::Completed => OperationOutcome::Completed,
                    rove_app::OperationOutcome::Cancelled => OperationOutcome::Cancelled,
                    rove_app::OperationOutcome::Failed => OperationOutcome::Failed,
                },
            },
        }
    }
}
