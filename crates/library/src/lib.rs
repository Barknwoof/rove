//! What Rove knows of the user's music, kept in step with the sources it comes from.
//!
//! So far this is the sync and what the user changes about items. Matching the same recording across sources, search and
//! downloads belong here as well (ARCHITECTURE.md section 3).

pub mod pending;
pub mod playlists;
pub mod sync;
