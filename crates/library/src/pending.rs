//! What the user changes about a source's items: stored here at once, and told to the source when it can be reached.

use rove_db::repo::pending::{self, Pending};
use rove_db::repo::{marks, sources};
use rove_db::rusqlite::Connection;
use rove_db::{DbError, WriteTx};
use rove_provider::{ErrorKind, PlayReport, Provider, ProviderError};
use rove_types::{ItemKey, ItemKind, SourceId};

const FAVOURITE: &str = "favourite";
const PLAY: &str = "play";

/// A change that the source has not been told yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub item: ItemKey,
    /// Since when it is a favourite, in Unix milliseconds. `None` if it is none any more.
    pub since_ms: Option<i64>,
}

impl Change {
    fn pending(&self) -> Pending {
        Pending {
            op: FAVOURITE.to_owned(),
            target: format!("{}:{}", self.item.kind, self.item.remote_id),
            payload: self
                .since_ms
                .map_or_else(|| "null".to_owned(), |since| since.to_string()),
        }
    }

    /// `None` for one that another version of Rove wrote and this one does not understand.
    fn read(source: &SourceId, from: &Pending) -> Option<Self> {
        let (kind, remote_id) = from.target.split_once(':')?;
        let kinds = [ItemKind::Track, ItemKind::Album, ItemKind::Artist];
        let kind = kinds.into_iter().find(|known| known.as_str() == kind)?;
        let since_ms = match from.payload.as_str() {
            "null" => None,
            since => Some(since.parse().ok()?),
        };
        (from.op == FAVOURITE).then(|| Self {
            item: ItemKey::new(source.clone(), kind, remote_id),
            since_ms,
        })
    }
}

/// Makes an item a favourite or not. With `tell`, its source is to be told with [`deliver`]. Returns false if the item
/// is not stored.
pub fn set_favourite(tx: &WriteTx<'_>, change: &Change, tell: bool) -> Result<bool, DbError> {
    let known = marks::set_starred(tx, &change.item, change.since_ms)?;
    if known && tell {
        pending::put(tx, &change.item.source, &change.pending())?;
    }
    Ok(known)
}

/// What is still to be told, oldest first.
pub fn waiting(conn: &Connection, source: &SourceId) -> Result<Vec<Change>, DbError> {
    let all = pending::list(conn, source)?;
    let all = all.iter().filter_map(|one| Change::read(source, one));
    Ok(all.collect())
}

/// A scan brings what the source knows. What it has not been told yet is set again.
pub(crate) fn keep(tx: &WriteTx<'_>, source: &SourceId) -> Result<(), DbError> {
    for change in waiting(tx, source)? {
        marks::set_starred(tx, &change.item, change.since_ms)?;
    }
    Ok(())
}

/// Tells the source. Repeating it does no harm.
pub async fn deliver(provider: &dyn Provider, change: &Change) -> Result<(), ProviderError> {
    // A provider may learn what its source can do only when it signs in.
    if provider.features().favourites.is_none() {
        provider.probe().await?;
    }
    let Some(favourites) = provider.features().favourites else {
        return Err(ErrorKind::Unsupported.into());
    };
    let favourite = change.since_ms.is_some();
    favourites.set_favourite(&change.item, favourite).await
}

/// The source knows the change, or will never take it.
pub fn done(tx: &WriteTx<'_>, change: &Change) -> Result<(), DbError> {
    // The source can have been removed meanwhile.
    if sources::get(tx, &change.item.source)?.is_some() {
        pending::done(tx, &change.item.source, &change.pending())?;
    }
    Ok(())
}

fn pending_play(play: &PlayReport) -> Pending {
    Pending {
        op: PLAY.to_owned(),
        // One track cannot start twice at the same time.
        target: format!("{}:{}", play.started_ms, play.track.remote_id),
        payload: "null".to_owned(),
    }
}

/// Notes a play that the source of its track is to be told.
pub fn add_play(tx: &WriteTx<'_>, play: &PlayReport) -> Result<(), DbError> {
    pending::put(tx, &play.track.source, &pending_play(play))
}

/// Notes a play again that the source did not take.
pub fn play_again(tx: &WriteTx<'_>, play: &PlayReport) -> Result<(), DbError> {
    // The source can have been removed meanwhile.
    if sources::get(tx, &play.track.source)?.is_some() {
        add_play(tx, play)?;
    }
    Ok(())
}

/// The plays that the source has not been told yet, oldest first.
pub fn plays_waiting(conn: &Connection, source: &SourceId) -> Result<Vec<PlayReport>, DbError> {
    let all = pending::list(conn, source)?.into_iter();
    let plays = all.filter(|one| one.op == PLAY).filter_map(|one| {
        let (started, remote_id) = one.target.split_once(':')?;
        Some(PlayReport {
            track: ItemKey::new(source.clone(), ItemKind::Track, remote_id),
            started_ms: started.parse().ok()?,
        })
    });
    let mut plays: Vec<_> = plays.collect();
    // One that was noted again comes last in the table.
    plays.sort_by_key(|play| play.started_ms);
    Ok(plays)
}

/// The source knows the play, or will never take it.
pub fn play_done(tx: &WriteTx<'_>, play: &PlayReport) -> Result<(), DbError> {
    if sources::get(tx, &play.track.source)?.is_some() {
        pending::done(tx, &play.track.source, &pending_play(play))?;
    }
    Ok(())
}
