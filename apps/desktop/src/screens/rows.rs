//! A list of the library as a Slint model that reads its rows from the core page by page.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use rove_app::{AlbumRow, ArtistRow, PageAnswer, TrackRow, ViewId, ViewInfo, ViewRows};
use rove_types::{ItemKey, ItemKind, RoveError, SourceId};
use slint::{Model, ModelNotify, ModelTracker};

use super::Spawn;
use super::pages::{PAGE, Pages, Request};
use crate::core::Core;
use crate::ui::RowData;

pub struct PagedRows {
    core: Rc<Core>,
    spawn: Spawn,
    view: ViewId,
    pages: RefCell<Pages<RowData>>,
    notify: ModelNotify,
    /// Told after each read whether it failed.
    report: Box<dyn Fn(bool)>,
    me: Weak<Self>,
}

impl PagedRows {
    /// Takes over the view and closes it in the end.
    pub fn new(
        core: Rc<Core>,
        spawn: Spawn,
        view: ViewInfo,
        report: impl Fn(bool) + 'static,
    ) -> Rc<Self> {
        Rc::new_cyclic(|me| Self {
            core,
            spawn,
            view: view.id,
            pages: RefCell::new(Pages::new(view.version, view.total)),
            notify: ModelNotify::default(),
            report: Box::new(report),
            me: me.clone(),
        })
    }

    /// The library changed. What is visible is read again; until then the old rows stay.
    pub fn outdated(&self) {
        self.pages.borrow_mut().outdated();
        self.show_again();
    }

    fn read(&self, request: Request) {
        let answer = self
            .core
            .page(self.view, request.version, request.offset, PAGE);
        let me = self.me.clone();
        (self.spawn)(Box::pin(async move {
            let answer = answer.await;
            if let Some(me) = me.upgrade() {
                me.answered(answer);
            }
        }));
    }

    fn answered(&self, answer: Result<PageAnswer, RoveError>) {
        (self.report)(answer.is_err());
        match answer {
            Ok(PageAnswer::Page(page)) => {
                let rows = row_data(page.rows);
                let count = rows.len();
                let (before, first) = {
                    let mut pages = self.pages.borrow_mut();
                    (pages.total(), pages.loaded(page.total, rows))
                };
                let (before, now) = (before as usize, page.total as usize);
                if now > before {
                    self.notify.row_added(before, now - before);
                } else if now < before {
                    self.notify.row_removed(now, before - now);
                }
                self.changed(first, count);
            }
            Ok(PageAnswer::Stale { version }) => {
                self.pages.borrow_mut().stale(version);
                self.show_again();
            }
            Err(error) => {
                tracing::error!(%error, "a page of a list could not be read");
                self.pages.borrow_mut().failed();
            }
        }
        self.read_next();
    }

    fn read_next(&self) {
        let request = self.pages.borrow_mut().next();
        if let Some(request) = request {
            self.read(request);
        }
    }

    /// Makes the interface ask again for the rows it shows, which are among those in memory.
    fn show_again(&self) {
        let held = self.pages.borrow().held();
        for first in held {
            self.changed(first, PAGE as usize);
        }
    }

    fn changed(&self, first: u32, count: usize) {
        let first = first as usize;
        let end = (first + count).min(self.row_count());
        for row in first..end {
            self.notify.row_changed(row);
        }
    }
}

impl Drop for PagedRows {
    fn drop(&mut self) {
        self.core.close_view(self.view);
    }
}

impl Model for PagedRows {
    type Data = RowData;

    fn row_count(&self) -> usize {
        self.pages.borrow().total() as usize
    }

    /// An empty row with `loaded: false` stands for one that is still being read.
    fn row_data(&self, row: usize) -> Option<RowData> {
        if row >= self.row_count() {
            return None;
        }
        let found = self.pages.borrow_mut().row(u32::try_from(row).ok()?);
        self.read_next();
        Some(found.unwrap_or_default())
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

fn row_data(rows: ViewRows) -> Vec<RowData> {
    match rows {
        ViewRows::Tracks(rows) => rows.into_iter().map(track).collect(),
        ViewRows::Albums(rows) => rows.into_iter().map(album).collect(),
        ViewRows::Artists(rows) => rows.into_iter().map(artist).collect(),
    }
}

pub(super) fn track(row: TrackRow) -> RowData {
    RowData {
        loaded: true,
        key: track_key(&row.key.source, &row.key.remote_id).into(),
        title: row.title.into(),
        artist: row.artist_text.into(),
        album: row.album_title.unwrap_or_default().into(),
        trailing: duration(row.duration_ms).into(),
        favourite: row.starred_ms.is_some(),
        is_album: false,
    }
}

/// Tells whether a row is the track that is playing.
pub(super) fn track_key(source: &SourceId, remote_id: &str) -> String {
    format!("{source} {remote_id}")
}

/// The track that [`track_key`] named. `None` if the text names none.
pub(super) fn track_of(key: &str) -> Option<ItemKey> {
    let (source, remote_id) = key.split_once(' ')?;
    let source = SourceId::new(source).ok()?;
    Some(ItemKey::new(source, ItemKind::Track, remote_id))
}

pub(super) fn album(row: AlbumRow) -> RowData {
    let year = row.year.map(|year| year.to_string());
    RowData {
        loaded: true,
        title: row.title.into(),
        artist: row.artist_text.into(),
        trailing: year.unwrap_or_default().into(),
        is_album: true,
        ..RowData::default()
    }
}

fn artist(row: ArtistRow) -> RowData {
    RowData {
        loaded: true,
        title: row.name.into(),
        ..RowData::default()
    }
}

/// `3:07`, or `1:02:03` from an hour on. Empty when the length is not known.
pub(super) fn duration(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, minutes, seconds) {
        (0, 0, 0) => String::new(),
        (0, ..) => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::duration;

    #[test]
    fn durations_read_like_a_clock() {
        assert_eq!(duration(0), "");
        assert_eq!(duration(7_900), "0:07");
        assert_eq!(duration(187_000), "3:07");
        assert_eq!(duration(3_723_000), "1:02:03");
    }
}
