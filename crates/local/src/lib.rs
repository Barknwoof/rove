//! Music in a folder on this device: finds FLAC files and reads their tags.
//!
//! So far: one full scan. Watching for changes and formats other than FLAC are not here yet.

mod scan;
mod tags;

pub use scan::{Scan, scan};
