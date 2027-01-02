//! Searching while the user types.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use rove_app::{PlayFrom, SearchLimits};
use slint::{ComponentHandle as _, ModelNotify, ModelRc};

use super::covers::Covers;
use super::rows::FoundRows;
use super::{Spawn, player, rows};
use crate::core::Core;
use crate::ui::{Finder, MainWindow};

const LIMITS: SearchLimits = SearchLimits {
    tracks: 200,
    albums: 8,
    // Their songs are found by their name.
    artists: 0,
};

pub struct Search {
    window: slint::Weak<MainWindow>,
    core: Rc<Core>,
    covers: Rc<Covers>,
    spawn: Spawn,
    shown: RefCell<Option<Rc<FoundRows>>>,
    /// The ids of the albums and of the songs, in the order of the rows.
    found: RefCell<(Vec<i64>, Vec<i64>)>,
    /// One search runs at a time. What was typed meanwhile is looked for next.
    busy: Cell<bool>,
    again: Cell<bool>,
    me: Weak<Self>,
}

impl Search {
    pub fn connect(
        window: &MainWindow,
        core: &Rc<Core>,
        covers: &Rc<Covers>,
        spawn: Spawn,
    ) -> Rc<Self> {
        let search = Rc::new_cyclic(|me| Self {
            window: window.as_weak(),
            core: Rc::clone(core),
            covers: Rc::clone(covers),
            spawn,
            shown: RefCell::default(),
            found: RefCell::default(),
            busy: Cell::new(false),
            again: Cell::new(false),
            me: me.clone(),
        });
        let me = search.me.clone();
        covers.on_arrived(move || {
            let shown = me
                .upgrade()
                .and_then(|search| search.shown.borrow().clone());
            if let Some(shown) = shown {
                shown.show_again();
            }
        });
        let finder = window.global::<Finder>();
        let me = search.me.clone();
        finder.on_look(move || {
            if let Some(search) = me.upgrade() {
                search.look();
            }
        });
        let me = search.me.clone();
        finder.on_play(move |row| {
            if let (Some(search), Ok(row)) = (me.upgrade(), usize::try_from(row)) {
                search.play(row);
            }
        });
        search
    }

    fn look(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if self.busy.get() {
            self.again.set(true);
            return;
        }
        let text = window.global::<Finder>().get_text();
        let wanted = text.trim().to_owned();
        if wanted.is_empty() && window.global::<Finder>().get_answered().is_empty() {
            return;
        }
        self.busy.set(true);
        let found = self.core.search(wanted.clone(), LIMITS);
        let me = self.me.clone();
        (self.spawn)(Box::pin(async move {
            let found = found.await;
            let Some(me) = me.upgrade() else {
                return;
            };
            me.busy.set(false);
            if let Some(window) = me.window.upgrade() {
                let finder = window.global::<Finder>();
                finder.set_failed(found.is_err());
                match found {
                    Ok(found) => {
                        *me.found.borrow_mut() = (
                            found.albums.iter().map(|album| album.id).collect(),
                            found.tracks.iter().map(|track| track.id).collect(),
                        );
                        let albums = found.albums.into_iter().map(rows::album);
                        let songs = found.tracks.into_iter().map(rows::track);
                        let rows = Rc::new(FoundRows {
                            rows: albums.chain(songs).collect(),
                            covers: Rc::clone(&me.covers),
                            notify: ModelNotify::default(),
                        });
                        finder.set_rows(ModelRc::from(Rc::clone(&rows)));
                        *me.shown.borrow_mut() = Some(rows);
                        finder.set_answered(wanted.into());
                    }
                    Err(error) => tracing::error!(%error, "a search failed"),
                }
            }
            if me.again.replace(false) {
                me.look();
            }
        }));
    }

    fn play(&self, row: usize) {
        let from = {
            let (albums, tracks) = &*self.found.borrow();
            match albums.get(row) {
                Some(id) => PlayFrom::Album { id: *id, row: 0 },
                None => PlayFrom::Found {
                    tracks: tracks.clone(),
                    row: u32::try_from(row - albums.len()).unwrap_or(0),
                },
            }
        };
        player::play(&self.core, self.spawn, from);
    }
}
