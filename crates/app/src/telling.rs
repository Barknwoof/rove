//! What a source is told: favourites, which are stored here at once, and plays. Both wait until it can be reached.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rove_db::repo::{marks, sources};
use rove_library::pending::{self, Change};
use rove_provider::{PlayReport, Provider};
use rove_types::{ErrorKind, ItemKey, RoveError, SourceId};

use crate::lock;
use crate::session::Rove;

const FIRST_PAUSE: Duration = Duration::from_secs(5);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);

/// Reading a source and telling it something take turns. Otherwise a page that was read before the source knew of a
/// change could be stored after the change is no longer remembered as untold, and undo it here.
#[derive(Default)]
pub(crate) struct Turns {
    sources: Mutex<HashMap<SourceId, Arc<tokio::sync::Mutex<()>>>>,
    playlists: Mutex<HashMap<SourceId, Arc<ChangedPlaylists>>>,
}

/// The playlists that Rove changed since the run that reads them began. Locked during each change, because the place of
/// a song is only right until the next one. A run only locks it to store what it read, so a change never waits for it.
pub(crate) type ChangedPlaylists = tokio::sync::Mutex<HashSet<ItemKey>>;

impl Turns {
    pub(crate) fn of(&self, source: &SourceId) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(lock(&self.sources).entry(source.clone()).or_default())
    }

    pub(crate) fn playlists_of(&self, source: &SourceId) -> Arc<ChangedPlaylists> {
        Arc::clone(lock(&self.playlists).entry(source.clone()).or_default())
    }
}

enum Told {
    Everything,
    /// The source cannot be reached. Later it may be.
    Later,
    /// Trying again by itself would not help.
    GivenUp,
}

impl Rove {
    pub fn is_favourite(&self, item: &ItemKey) -> Result<bool, RoveError> {
        Ok(self.db.read(|conn| marks::starred(conn, item))?.is_some())
    }

    /// Makes a track, album or artist a favourite, or not. It is done once it is stored. A server is told in the
    /// background, if need be after the next start.
    pub fn set_favourite(
        self: &Arc<Self>,
        item: ItemKey,
        favourite: bool,
    ) -> impl Future<Output = Result<(), RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_blocking(move |this| {
            let source = this.db.read(|conn| sources::get(conn, &item.source))?;
            let tell = source.is_some_and(|source| source.kind == rove_subsonic::KIND);
            let change = Change {
                item,
                since_ms: favourite.then(|| this.now_ms()),
            };
            let id = change.item.source.clone();
            if !this.write_library(move |tx| pending::set_favourite(tx, &change, tell))? {
                return Err(RoveError::NotFound { what: "item" });
            }
            if tell {
                rove.tell_source(id);
            }
            Ok(())
        })
    }

    /// Whether servers are told what was played. Plays that wait already are still told.
    pub fn set_report_plays(&self, report: bool) -> Result<(), RoveError> {
        self.update_config(|config| config.history.report_plays = report)
    }

    /// Tells a source what it has not been told, and goes on trying while it is away. Does not block.
    pub(crate) fn tell_source(self: &Arc<Self>, id: SourceId) {
        // Whoever is at it already looks again before the end.
        let Some(mut telling) = Telling::start(self, &id) else {
            return;
        };
        let rove = Arc::clone(self);
        // It starts by itself. Closing ends it, and the next start goes on.
        drop(
            self.run_operation(self.new_operation(), move |_| async move {
                let mut pause = FIRST_PAUSE;
                loop {
                    match rove.tell_once(&id).await? {
                        Told::GivenUp => return Ok(()),
                        Told::Later => {
                            tokio::time::sleep(pause).await;
                            pause = (pause * 2).min(LONGEST_PAUSE);
                            continue;
                        }
                        Told::Everything => drop(telling),
                    }
                    // What came after the last look found someone at it.
                    if rove.untold(&id).await?.is_empty() {
                        return Ok(());
                    }
                    match Telling::start(&rove, &id) {
                        Some(again) => telling = again,
                        None => return Ok(()),
                    }
                }
            }),
        );
    }

    async fn untold(self: &Arc<Self>, id: &SourceId) -> Result<Untold, RoveError> {
        let id = id.clone();
        self.in_background(move |rove| {
            Ok(rove.db.read(|conn| {
                Ok(Untold {
                    changes: pending::waiting(conn, &id)?,
                    plays: pending::plays_waiting(conn, &id)?,
                })
            })?)
        })
        .await
    }

    async fn tell_once(self: &Arc<Self>, id: &SourceId) -> Result<Told, RoveError> {
        let _turn = self.turns.of(id).lock_owned().await;
        let waiting = self.untold(id).await?;
        if waiting.is_empty() {
            return Ok(Told::Everything);
        }
        let provider = self.provider_of(id).await?;
        for change in waiting.changes {
            if let Err(error) = pending::deliver(&*provider, &change).await {
                tracing::warn!(source = %id, %error, "a source did not take a favourite");
                if let Some(told) = told(error.kind) {
                    return Ok(told);
                }
            }
            self.in_background(move |rove| {
                Ok(rove.db.write(move |tx| pending::done(tx, &change))?)
            })
            .await?;
        }
        if !waiting.plays.is_empty() {
            return self.tell_plays(id, &*provider, waiting.plays).await;
        }
        Ok(Told::Everything)
    }

    /// A play that is told twice counts twice. So each is forgotten before it is told, and only noted again if the
    /// server surely did not count it. An unclear answer, closing or a crash can cost that one play. The server is
    /// greeted first, now and after an unclear answer, so that it is not more than one.
    async fn tell_plays(
        self: &Arc<Self>,
        id: &SourceId,
        provider: &dyn Provider,
        plays: Vec<PlayReport>,
    ) -> Result<Told, RoveError> {
        if let Err(error) = provider.probe().await {
            tracing::warn!(source = %id, %error, "a source was not told what was played");
            return Ok(told(error.kind).unwrap_or(Told::GivenUp));
        }
        for play in plays {
            let told_now = play.clone();
            self.in_background(move |rove| {
                Ok(rove.db.write(move |tx| pending::play_done(tx, &told_now))?)
            })
            .await?;
            let answer = match provider.features().play_reports {
                Some(reports) => reports.submit(std::slice::from_ref(&play)).await,
                None => Err(ErrorKind::Unsupported.into()),
            };
            let Err(error) = answer else {
                continue;
            };
            tracing::warn!(source = %id, %error, "a source did not take a play");
            let Some(told) = told(error.kind) else {
                continue;
            };
            if !matches!(
                error.kind,
                ErrorKind::Timeout | ErrorKind::BadResponse | ErrorKind::ServerFault
            ) {
                self.in_background(move |rove| {
                    Ok(rove.db.write(move |tx| pending::play_again(tx, &play))?)
                })
                .await?;
            }
            return Ok(told);
        }
        Ok(Told::Everything)
    }
}

/// What a source has not been told yet.
struct Untold {
    changes: Vec<Change>,
    plays: Vec<PlayReport>,
}

impl Untold {
    fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.plays.is_empty()
    }
}

/// How it goes on after an error. `None` leaves out the one thing that was told.
fn told(error: ErrorKind) -> Option<Told> {
    match error {
        // It will never take this one. The next full reading shows what it has instead.
        ErrorKind::NotFound | ErrorKind::Unsupported | ErrorKind::NotPermitted => None,
        // Asking again could lock the account. The next start or reading tries again.
        ErrorKind::AuthRejected | ErrorKind::AuthLockedOut => Some(Told::GivenUp),
        _ => Some(Told::Later),
    }
}

/// Takes the source out of the set again, however the work ends.
struct Telling(Arc<Rove>, SourceId);

impl Telling {
    fn start(rove: &Arc<Rove>, id: &SourceId) -> Option<Self> {
        let first = lock(&rove.telling).insert(id.clone());
        first.then(|| Self(Arc::clone(rove), id.clone()))
    }
}

impl Drop for Telling {
    fn drop(&mut self) {
        lock(&self.0.telling).remove(&self.1);
    }
}
