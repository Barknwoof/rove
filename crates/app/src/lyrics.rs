//! Lyrics of a track, asked for when they are to be shown.

use std::future::Future;
use std::sync::Arc;

use rove_db::repo::sources;
use rove_types::{ItemKey, Lyrics, RoveError};

use crate::session::Rove;

impl Rove {
    /// Every version that the track's server has, for example one per language. If it has none or is away, those of
    /// LRCLIB, if the user allows that. Empty when there are none. Only those of LRCLIB are kept.
    pub fn lyrics(
        self: &Arc<Self>,
        track: ItemKey,
    ) -> impl Future<Output = Result<Vec<Lyrics>, RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_operation(self.new_operation(), move |_| async move {
            let own = rove.server_lyrics(&track).await;
            if own.as_ref().is_ok_and(|found| !found.is_empty()) {
                return own;
            }
            match rove.online_lyrics(&track).await {
                Ok(Some(lyrics)) => Ok(vec![lyrics]),
                Ok(None) => own,
                // What the server said matters more.
                Err(error) => own.and(Err(error)),
            }
        })
    }

    /// A folder has none so far.
    async fn server_lyrics(self: &Arc<Self>, track: &ItemKey) -> Result<Vec<Lyrics>, RoveError> {
        let id = track.source.clone();
        let source = self
            .in_background(move |rove| Ok(rove.db.read(|conn| sources::get(conn, &id))?))
            .await?;
        if source.is_none_or(|source| source.kind != rove_subsonic::KIND) {
            return Ok(Vec::new());
        }
        let provider = self.provider_of(&track.source).await?;
        let Some(feature) = provider.features().lyrics else {
            return Ok(Vec::new());
        };
        let found = feature.lyrics(track).await;
        found.map_err(|error| error.for_source(track.source.clone()))
    }
}
