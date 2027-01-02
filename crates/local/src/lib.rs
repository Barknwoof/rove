//! Music in a folder on this device: finds music files and reads their tags.
//!
//! So far: one full scan. Watching for changes is not here yet, and neither is Opus.

mod riff;
mod scan;
mod tags;

pub use scan::{Scan, scan};
