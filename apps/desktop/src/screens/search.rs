//! Searching while the user types.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use rove_app::{PlayFrom, SearchLimits};
use slint::{ComponentHandle as _, Model as _, ModelNotify, ModelRc};

use super::covers::Covers;
use super::library::{Library, What};
use super::rows::FoundRows;
use super::{Spawn, player, rows};
use crate::core::Core;
use crate::ui::{Finder, MainWindow};

const LIMITS: SearchLimits = SearchLimits {
    tracks: 200,
    albums: 8,
    artists: 5,
};

pub struct Search {
    window: slint::Weak<MainWindow>,
    core: Rc<Core>,
    covers: Rc<Covers>,
    spawn: Spawn,
    shown: RefCell<Option<Rc<FoundRows>>>,
    /// What the rows before the songs open.
    places: RefCell<Vec<What>>,
    songs: RefCell<Vec<i64>>,
    library: Rc<Library>,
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
        library: &Rc<Library>,
        spawn: Spawn,
    ) -> Rc<Self> {
        let search = Rc::new_cyclic(|me| Self {
            window: window.as_weak(),
            core: Rc::clone(core),
            covers: Rc::clone(covers),
            spawn,
            shown: RefCell::default(),
            places: RefCell::default(),
            songs: RefCell::default(),
            library: Rc::clone(library),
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
        finder.on_choose(move |row| {
            if let (Some(search), Ok(row)) = (me.upgrade(), usize::try_from(row)) {
                search.choose(row);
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
                        let artists = found.artists.iter().map(|one| What::Artist(one.id));
                        let albums = found.albums.iter().map(|one| What::Album(one.id));
                        me.places.replace(artists.chain(albums).collect());
                        me.songs
                            .replace(found.tracks.iter().map(|one| one.id).collect());
                        let artists = found.artists.into_iter().map(rows::artist);
                        let albums = found.albums.into_iter().map(rows::album);
                        let songs = found.tracks.into_iter().map(rows::track);
                        let rows = Rc::new(FoundRows {
                            rows: artists.chain(albums).chain(songs).collect(),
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

    fn choose(&self, row: usize) {
        let places = self.places.borrow();
        if let Some(what) = places.get(row) {
            let data = (self.shown.borrow().as_ref()).and_then(|rows| rows.row_data(row));
            self.library.visit(*what, data.unwrap_or_default());
            return;
        }
        let from = PlayFrom::Found {
            tracks: self.songs.borrow().clone(),
            row: u32::try_from(row - places.len()).unwrap_or(0),
        };
        player::play(&self.core, self.spawn, from);
    }
}
