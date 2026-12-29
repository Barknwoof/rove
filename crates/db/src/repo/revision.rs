//! Numbers that tell a client whether a list moved since it read a page.
//!
//! They live in the database and change in the same transaction as the rows, so a reader always
//! sees the number that belongs to its snapshot. The catalogue and source functions raise them;
//! callers only read.

use std::collections::BTreeSet;

use rove_types::ItemKind;
use rusqlite::Connection;

use super::settings;
use crate::{DbError, WriteTx};

const KEY: &str = "library.revisions";

/// The kinds that have a revision.
pub(super) const LISTED: [ItemKind; 3] = [ItemKind::Track, ItemKind::Album, ItemKind::Artist];

/// The revision at which items of each kind last changed. Later changes have larger numbers, also
/// across kinds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Revisions {
    pub tracks: u64,
    pub albums: u64,
    pub artists: u64,
}

pub fn get(conn: &Connection) -> Result<Revisions, DbError> {
    let Some(text) = settings::get(conn, KEY)? else {
        return Ok(Revisions::default());
    };
    let invalid = || DbError::Invalid("library revisions");
    let mut numbers = text.split(' ').map(|number| number.parse::<u64>().ok());
    let mut next = || numbers.next().flatten().ok_or_else(invalid);
    Ok(Revisions {
        tracks: next()?,
        albums: next()?,
        artists: next()?,
    })
}

/// Gives every kind in `kinds` the next revision. A rescan that finds nothing new counts as well,
/// because telling the difference would cost a comparison of every column.
pub(super) fn bump(tx: &WriteTx<'_>, kinds: &BTreeSet<ItemKind>) -> Result<(), DbError> {
    if kinds.is_empty() {
        return Ok(());
    }
    let old = get(tx)?;
    let next = old.tracks.max(old.albums).max(old.artists) + 1;
    let pick = |kind, old| if kinds.contains(&kind) { next } else { old };
    let new = [
        pick(ItemKind::Track, old.tracks),
        pick(ItemKind::Album, old.albums),
        pick(ItemKind::Artist, old.artists),
    ];
    settings::set(tx, KEY, &new.map(|number| number.to_string()).join(" "))
}
