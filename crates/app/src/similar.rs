//! Artists to go on with, worked out on this device.

use rove_intel::artists::{self, Recommendations, Similar};
use rove_types::RoveError;

use crate::session::Rove;

impl Rove {
    /// The artists of the library closest to one, by its [`ArtistRow::id`](crate::ArtistRow::id). An artist that several
    /// sources have comes once.
    pub fn similar_artists(&self, artist: i64, limit: u32) -> Result<Vec<Similar>, RoveError> {
        let found = self
            .db
            .read(|conn| artists::similar(conn, artist, limit as usize))?;
        found.ok_or(RoveError::NotFound { what: "artist" })
    }

    /// Artists of the library that were hardly heard, close to those the listener likes. It changes once a day, and with
    /// the library and the history.
    pub fn recommended_artists(&self, limit: u32) -> Result<Recommendations, RoveError> {
        let now = self.now_ms();
        Ok(self
            .db
            .read(|conn| artists::recommended(conn, now, limit as usize))?)
    }
}
