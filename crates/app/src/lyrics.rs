//! Lyrics of a track, asked for when they are to be shown.

use std::future::Future;
use std::sync::Arc;

use rove_db::repo::sources;
use rove_types::{ItemKey, Lyrics, RoveError};

use crate::session::Rove;

impl Rove {
    /// Every version that the track's server has, for example one per language. Empty when there are none. A folder has
    /// none so far. They are not kept, so they are not there while the server is away.
    pub fn lyrics(
        self: &Arc<Self>,
        track: ItemKey,
    ) -> impl Future<Output = Result<Vec<Lyrics>, RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_operation(self.new_operation(), move |_| async move {
            let id = track.source.clone();
            let source = rove
                .in_background(move |rove| Ok(rove.db.read(|conn| sources::get(conn, &id))?))
                .await?;
            if source.is_none_or(|source| source.kind != rove_subsonic::KIND) {
                return Ok(Vec::new());
            }
            let provider = rove.provider_of(&track.source).await?;
            let Some(feature) = provider.features().lyrics else {
                return Ok(Vec::new());
            };
            let found = feature.lyrics(&track).await;
            found.map_err(|error| error.for_source(track.source.clone()))
        })
    }
}
