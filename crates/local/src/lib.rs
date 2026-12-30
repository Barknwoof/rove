//! Music in a folder on this device: finds music files and reads their tags.
//!
//! So far: one full scan. On desktops a folder can also be watched for changes. Opus is not here yet.

mod scan;
mod tags;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod watch;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub use watch::{Watch, watch};

pub use scan::{Scan, scan};
