//! Playback: owns the queue, decodes ahead into a ring buffer and feeds a sound device (ARCHITECTURE.md section 6.1).
//!
//! [`Player`] does the work in small steps and has no thread of its own, so tests can drive it exactly.
//! [`Engine`] runs one on a thread. Today one thread both takes commands and decodes, and sources are local, so there
//! are no loader threads yet.

mod command;
mod listen;
mod player;
mod ring;
mod thread;

pub use command::{Command, Event};
pub use listen::{Ended, Listen};
pub use player::{Open, Player};
pub use thread::{Engine, Told};
