//! Playback: owns the queue, decodes ahead into a ring buffer and feeds a sound device (ARCHITECTURE.md section 6.1).
//!
//! [`Player`] does the work in small steps and has no thread of its own, so tests can drive it exactly.
//! [`Engine`] runs one on a thread. One thread both takes commands and decodes. What comes from a server is
//! opened on a thread of its own and read from a [`RemoteSource`], so that the music does not wait for the network.

mod command;
mod listen;
mod player;
mod remote;
mod ring;
mod thread;

pub use command::{Command, Event};
pub use listen::{Ended, Listen};
pub use player::{Open, Player};
pub use remote::{Fetch, RemoteSource};
pub use thread::{Engine, QueueState, Told};
