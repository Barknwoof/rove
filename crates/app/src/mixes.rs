//! Keeping the mixes up to date while the program runs.

use std::sync::{Arc, Weak};
use std::time::Duration;

use rove_intel::mixes::{self, Reason};
use rove_types::RoveError;
use tokio::sync::Notify;
use tokio::time::timeout;

use crate::session::Rove;

/// A sync stores many batches, and one look at the library after them is enough.
const SETTLE: Duration = Duration::from_secs(3);
/// But a long sync should not keep a new user waiting for the first mixes.
const LONGEST_SETTLE: Duration = Duration::from_secs(30);
/// How often to see whether a new day began. Timers stop while a computer sleeps, so waiting for midnight would not do.
const NEW_DAY: Duration = Duration::from_secs(10 * 60);

impl Rove {
    /// Makes the mixes again if the library, the history or the day changed. It happens by itself a few seconds after
    /// each change, so only tests and a user who asks for it need this.
    pub fn refresh_mixes(&self) -> Result<(), RoveError> {
        let now = self.now_ms();
        // Made outside the writer, because it takes a while.
        let Some(fresh) = self.db.read(|conn| mixes::prepare(conn, now))? else {
            return Ok(());
        };
        self.write_library(move |tx| mixes::store(tx, &fresh, now))
    }

    /// Why each song of a mix is in it, in the order of [`ViewKind::PlaylistTracks`](crate::ViewKind::PlaylistTracks).
    pub fn mix_reasons(&self, id: i64) -> Result<Vec<Option<Reason>>, RoveError> {
        Ok(self.db.read(|conn| mixes::reasons(conn, id))?)
    }

    /// Ends when the session does, which it does not keep open.
    pub(crate) fn keep_mixes_fresh(self: &Arc<Self>) {
        let changed = Arc::clone(&self.mixes_changed);
        self.handle.spawn(keep(Arc::downgrade(self), changed));
    }
}

async fn keep(rove: Weak<Rove>, changed: Arc<Notify>) {
    loop {
        // Also at the start, because the day may be another one.
        let settled = async { while timeout(SETTLE, changed.notified()).await.is_ok() {} };
        // Either way it is time to look.
        let _ = timeout(LONGEST_SETTLE, settled).await;
        let Some(rove) = rove.upgrade() else {
            return;
        };
        if let Err(error) = rove.in_background(Rove::refresh_mixes).await {
            tracing::warn!(%error, "the mixes were not refreshed");
        }
        drop(rove);
        let _ = timeout(NEW_DAY, changed.notified()).await;
    }
}
