//! What the sections that show music contain.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use rove_app::{AlbumOrder, PlayFrom, TrackOrder, ViewKind};
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString};

use super::Spawn;
use super::covers::Covers;
use super::player;
use super::rows::{PagedRows, track_of};
use crate::core::Core;
use crate::ui::{Catalogue, Finder, MainWindow, Section, Sections};

pub struct Library {
    window: slint::Weak<MainWindow>,
    core: Rc<Core>,
    covers: Rc<Covers>,
    spawn: Spawn,
    /// The list of the current section. There is one at a time.
    list: RefCell<Option<Rc<PagedRows>>>,
    /// The playlist whose songs are shown.
    inside: RefCell<Option<Inside>>,
    /// Counts the lists that were asked for, so that a late answer for an earlier one is dropped.
    turn: Cell<u64>,
    refresh: Cell<Refresh>,
    me: Weak<Self>,
}

#[derive(Clone)]
struct Inside {
    playlist: i64,
    title: SharedString,
}

/// A scan sends ten changes a second. They must not pile up behind a slow disk.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Refresh {
    Idle,
    Running,
    RunAgain,
}

/// `None` for a section that has no list of its own yet.
fn kind(section: Section) -> Option<ViewKind> {
    match section {
        Section::Albums => Some(ViewKind::Albums(AlbumOrder::Artist)),
        Section::Artists => Some(ViewKind::Artists),
        Section::Playlists => Some(ViewKind::Playlists),
        _ => song_order(section).map(ViewKind::Tracks),
    }
}

/// The order of a section that lists songs.
pub(super) fn song_order(section: Section) -> Option<TrackOrder> {
    match section {
        Section::Songs => Some(TrackOrder::Title),
        Section::Favourites => Some(TrackOrder::Favourites),
        Section::RecentlyAdded => Some(TrackOrder::RecentlyAdded),
        _ => None,
    }
}

impl Library {
    pub fn connect(
        window: &MainWindow,
        core: &Rc<Core>,
        covers: &Rc<Covers>,
        spawn: Spawn,
    ) -> Rc<Self> {
        let library = Rc::new_cyclic(|me| Self {
            window: window.as_weak(),
            core: Rc::clone(core),
            covers: Rc::clone(covers),
            spawn,
            list: RefCell::default(),
            inside: RefCell::default(),
            turn: Cell::new(0),
            refresh: Cell::new(Refresh::Idle),
            me: me.clone(),
        });
        let weak = Rc::downgrade(&library);
        covers.on_arrived(move || {
            let list = weak
                .upgrade()
                .and_then(|library| library.list.borrow().clone());
            if let Some(list) = list {
                list.show_again();
            }
        });
        let catalogue = window.global::<Catalogue>();
        let weak = Rc::downgrade(&library);
        catalogue.on_show(move |section| {
            if let Some(library) = weak.upgrade() {
                library.show(section, None);
            }
        });
        let weak = Rc::downgrade(&library);
        catalogue.on_open(move |row| {
            if let (Some(library), Ok(row)) = (weak.upgrade(), u32::try_from(row)) {
                library.open(row);
            }
        });
        let weak = Rc::downgrade(&library);
        catalogue.on_play_inside(move |row| {
            if let (Some(library), Ok(row)) = (weak.upgrade(), u32::try_from(row)) {
                let inside = library.inside.borrow().clone();
                if let Some(Inside { playlist: id, .. }) = inside {
                    let from = PlayFrom::Playlist { id, row };
                    player::play(&library.core, library.spawn, from);
                }
            }
        });
        let weak = Rc::downgrade(&library);
        catalogue.on_changed(move || {
            if let Some(library) = weak.upgrade() {
                library.changed();
            }
        });
        let weak = Rc::downgrade(&library);
        catalogue.on_set_favourite(move |key, favourite| {
            if let (Some(library), Some(track)) = (weak.upgrade(), track_of(&key)) {
                // The list is read again once it is stored.
                let stored = library.core.set_favourite(track, favourite);
                (library.spawn)(Box::pin(async move {
                    if let Err(error) = stored.await {
                        tracing::error!(%error, "a favourite was not stored");
                    }
                }));
            }
        });
        library
    }

    fn changed(&self) {
        self.refresh();
        if let Some(window) = self.window.upgrade() {
            player::show_favourite(&window, &self.core, self.spawn);
            window.global::<Finder>().invoke_look();
        }
        let list = self.list.borrow().clone();
        match list {
            Some(list) if list.row_count() > 0 => list.outdated(),
            _ => {
                if let Some(window) = self.window.upgrade() {
                    let inside = self.inside.borrow().clone();
                    self.show(window.global::<Sections>().get_current(), inside);
                }
            }
        }
    }

    /// Opens the playlist at this row.
    fn open(&self, row: u32) {
        let named = (self.list.borrow().as_ref()).and_then(|list| list.named(row));
        let Some((playlist, title)) = named else {
            return;
        };
        self.show(Section::Playlists, Some(Inside { playlist, title }));
        let refreshed = self.core.refresh_playlist(playlist);
        (self.spawn)(Box::pin(async move {
            // What was stored is shown anyway.
            if let Err(error) = refreshed.await {
                tracing::warn!(%error, "a playlist was not read again");
            }
        }));
    }

    /// Opens the list of a section, if it has one, or what is inside one of its rows.
    fn show(&self, section: Section, inside: Option<Inside>) {
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let kind = match &inside {
            Some(inside) => Some(ViewKind::PlaylistTracks(inside.playlist)),
            None => kind(section),
        };
        let Some(kind) = kind else {
            self.set_list(None, None);
            return;
        };
        let opened = self.core.open_view(kind);
        let me = self.me.clone();
        (self.spawn)(Box::pin(async move {
            let opened = opened.await;
            let Some(me) = me.upgrade() else {
                return;
            };
            if me.turn.get() != turn {
                if let Ok(view) = opened {
                    me.core.close_view(view.id);
                }
                return;
            }
            me.report(opened.is_err());
            match opened {
                Ok(view) => {
                    let report = me.me.clone();
                    let rows = PagedRows::new(
                        Rc::clone(&me.core),
                        Rc::clone(&me.covers),
                        me.spawn,
                        view,
                        move |failed| {
                            if let Some(library) = report.upgrade() {
                                library.report(failed);
                            }
                        },
                    );
                    me.set_list(Some(rows), inside);
                }
                Err(error) => {
                    tracing::error!(%error, "a list could not be opened");
                    me.set_list(None, None);
                }
            }
            if let Some(window) = me.window.upgrade() {
                window.global::<Catalogue>().set_listed(section);
            }
        }));
    }

    fn set_list(&self, list: Option<Rc<PagedRows>>, inside: Option<Inside>) {
        if let Some(window) = self.window.upgrade() {
            let catalogue = window.global::<Catalogue>();
            catalogue.set_inside(inside.is_some());
            let title = inside.as_ref().map(|inside| inside.title.clone());
            catalogue.set_inside_title(title.unwrap_or_default());
            let rows = list.clone().map_or_else(ModelRc::default, ModelRc::from);
            catalogue.set_rows(rows);
        }
        self.inside.replace(inside);
        self.list.replace(list);
    }

    fn report(&self, failed: bool) {
        if let Some(window) = self.window.upgrade() {
            window.global::<Catalogue>().set_failed(failed);
        }
    }

    /// Reads what the user has. The empty states depend on it.
    pub fn refresh(&self) {
        if self.refresh.get() != Refresh::Idle {
            self.refresh.set(Refresh::RunAgain);
            return;
        }
        self.refresh.set(Refresh::Running);
        let overview = self.core.overview();
        let me = self.me.clone();
        (self.spawn)(Box::pin(async move {
            let overview = overview.await;
            let Some(me) = me.upgrade() else {
                return;
            };
            if let Some(window) = me.window.upgrade() {
                let catalogue = window.global::<Catalogue>();
                match overview {
                    Ok(overview) => {
                        catalogue.set_has_sources(overview.sources > 0);
                        catalogue.set_has_music(overview.tracks > 0);
                        catalogue.set_known(true);
                    }
                    Err(error) => tracing::error!(%error, "the library could not be counted"),
                }
            }
            if me.refresh.replace(Refresh::Idle) == Refresh::RunAgain {
                me.refresh();
            }
        }));
    }
}
