//! What the sections that show music contain.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use rove_app::{AlbumOrder, Kept, PlayFrom, TrackOrder, ViewKind};
use rove_types::RoveError;
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString};

use super::Spawn;
use super::covers::Covers;
use super::mixes;
use super::player;
use super::rows::{PagedRows, track_of};
use crate::core::Core;
use crate::ui::{
    Catalogue, ChangeState, Downloads, Finder, MainWindow, RowData, Rows, Section, Sections,
    Visibility,
};

pub struct Library {
    window: slint::Weak<MainWindow>,
    core: Rc<Core>,
    covers: Rc<Covers>,
    spawn: Spawn,
    /// The list of the current section. There is one at a time.
    list: RefCell<Option<Rc<PagedRows>>>,
    /// What was opened, from the section inwards. The last one is shown.
    inside: RefCell<Vec<Inside>>,
    /// What is opened as soon as the window is in its section.
    arriving: RefCell<Option<Inside>>,
    /// Counts the lists that were asked for, so that a late answer for an earlier one is dropped.
    turn: Cell<u64>,
    refresh: Cell<Refresh>,
    me: Weak<Self>,
}

/// Something that was opened from a list.
#[derive(Clone)]
struct Inside {
    what: What,
    title: SharedString,
    /// Such as the artist and the year of an album.
    detail: SharedString,
    /// A playlist that this account may change.
    editable: bool,
    visibility: Visibility,
    /// Where it was in its list, to come back to it.
    row: i32,
}

impl Inside {
    fn new(what: What, data: RowData, row: i32) -> Self {
        let details = [data.artist.as_str(), data.trailing.as_str()];
        let details: Vec<_> = details
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect();
        Self {
            what,
            title: data.title,
            detail: details.join(" · ").into(),
            editable: data.editable,
            visibility: data.visibility,
            row,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum What {
    Album(i64),
    Artist(i64),
    Playlist(i64),
    /// A playlist that Rove made.
    Mix(i64),
}

impl What {
    /// The section whose list has it.
    fn section(self) -> Section {
        match self {
            Self::Album(_) => Section::Albums,
            Self::Artist(_) => Section::Artists,
            Self::Playlist(_) => Section::Playlists,
            Self::Mix(_) => Section::Discovery,
        }
    }

    /// What is downloaded with it.
    fn kept(self) -> Option<Kept> {
        match self {
            Self::Album(id) => Some(Kept::Album(id)),
            Self::Playlist(id) => Some(Kept::Playlist(id)),
            // A mix has other songs tomorrow.
            Self::Artist(_) | Self::Mix(_) => None,
        }
    }

    fn view(self) -> ViewKind {
        match self {
            Self::Album(id) => ViewKind::AlbumTracks(id),
            Self::Artist(id) => ViewKind::ArtistAlbums(id),
            Self::Playlist(id) | Self::Mix(id) => ViewKind::PlaylistTracks(id),
        }
    }
}

fn rows_of(view: ViewKind) -> Rows {
    match view {
        ViewKind::Tracks(_) | ViewKind::AlbumTracks(_) | ViewKind::PlaylistTracks(_) => Rows::Songs,
        ViewKind::Albums(_) | ViewKind::ArtistAlbums(_) => Rows::Albums,
        ViewKind::Artists => Rows::Artists,
        ViewKind::Playlists | ViewKind::Mixes => Rows::Playlists,
    }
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
        Section::Discovery => Some(ViewKind::Mixes),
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
            arriving: RefCell::default(),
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
                match library.arriving.take() {
                    Some(inside) => library.show(section, vec![inside], -1),
                    None => library.leave(section, 0),
                }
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
                let what = library.inside.borrow().last().map(|inside| inside.what);
                let from = match what {
                    Some(What::Album(id)) => PlayFrom::Album { id, row },
                    Some(What::Playlist(id) | What::Mix(id)) => PlayFrom::Playlist { id, row },
                    Some(What::Artist(_)) | None => return,
                };
                player::play(&library.core, library.spawn, from);
            }
        });
        let weak = Rc::downgrade(&library);
        catalogue.on_back(move |section| {
            if let Some(library) = weak.upgrade() {
                let depth = library.inside.borrow().len();
                library.leave(section, depth.saturating_sub(1));
            }
        });
        let weak = Rc::downgrade(&library);
        catalogue.on_take_out(move |row| {
            if let (Some(library), Ok(row)) = (weak.upgrade(), u32::try_from(row)) {
                library.take_out(row);
            }
        });
        let weak = Rc::downgrade(&library);
        catalogue.on_rename(move |name| {
            if let Some(library) = weak.upgrade() {
                library.rename(&name);
            }
        });
        let weak = Rc::downgrade(&library);
        catalogue.on_set_public(move |public| {
            if let Some(library) = weak.upgrade() {
                library.set_public(public);
            }
        });
        let weak = Rc::downgrade(&library);
        catalogue.on_delete_playlist(move || {
            if let Some(library) = weak.upgrade() {
                library.delete();
            }
        });
        let weak = Rc::downgrade(&library);
        catalogue.on_download(move || {
            if let Some(library) = weak.upgrade()
                && let Some(kept) = library.kept()
            {
                library.keep(library.core.download(kept));
            }
        });
        let weak = Rc::downgrade(&library);
        catalogue.on_remove_download(move || {
            if let Some(library) = weak.upgrade()
                && let Some(kept) = library.kept()
            {
                library.keep(library.core.remove_download(kept));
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

    /// What the buttons for downloads are about.
    fn kept(&self) -> Option<Kept> {
        self.inside.borrow().last()?.what.kept()
    }

    /// Waits for what was asked and shows how things are then.
    fn keep(&self, asked: impl Future<Output = Result<(), RoveError>> + 'static) {
        let me = self.me.clone();
        (self.spawn)(Box::pin(async move {
            if let Err(error) = asked.await {
                tracing::error!(%error, "a download was not changed");
            }
            if let Some(me) = me.upgrade() {
                me.show_downloads();
            }
        }));
    }

    fn show_downloads(&self) {
        let Some(kept) = self.kept() else {
            return;
        };
        let progress = self.core.download_progress(kept);
        let me = self.me.clone();
        (self.spawn)(Box::pin(async move {
            let progress = progress.await;
            let Some(me) = me.upgrade() else {
                return;
            };
            match (progress, me.window.upgrade()) {
                (Ok(progress), Some(window)) if me.kept() == Some(kept) => {
                    let number = |count| i32::try_from(count).unwrap_or(i32::MAX);
                    window.global::<Catalogue>().set_downloads(Downloads {
                        songs: number(progress.tracks),
                        done: number(progress.done),
                        waiting: number(progress.waiting),
                        failed: number(progress.failed),
                    });
                }
                (Err(error), _) => tracing::error!(%error, "the downloads could not be counted"),
                (Ok(_), _) => {}
            }
        }));
    }

    fn changed(&self) {
        self.refresh();
        self.show_downloads();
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
                    self.show(window.global::<Sections>().get_current(), inside, -1);
                }
            }
        }
    }

    /// Goes to the section of something that was found elsewhere, and opens it there.
    pub(super) fn visit(&self, what: What, data: RowData) {
        if let Some(window) = self.window.upgrade() {
            self.arriving.replace(Some(Inside::new(what, data, -1)));
            window.global::<Sections>().set_current(what.section());
        }
    }

    /// Opens the album, artist or playlist at this row.
    fn open(&self, row: u32) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let named = (self.list.borrow().as_ref()).and_then(|list| list.named(row));
        let Some((id, data)) = named else {
            return;
        };
        let section = window.global::<Sections>().get_current();
        let what = match window.global::<Catalogue>().get_shown() {
            Rows::Albums => What::Album(id),
            Rows::Artists => What::Artist(id),
            Rows::Playlists if section == Section::Discovery => What::Mix(id),
            Rows::Playlists => What::Playlist(id),
            Rows::Songs => return,
        };
        let mut inside = self.inside.borrow().clone();
        inside.push(Inside::new(what, data, i32::try_from(row).unwrap_or(-1)));
        self.show(section, inside, -1);
        if let What::Playlist(id) = what {
            let refreshed = self.core.refresh_playlist(id);
            (self.spawn)(Box::pin(async move {
                // What was stored is shown anyway.
                if let Err(error) = refreshed.await {
                    tracing::warn!(%error, "a playlist was not read again");
                }
            }));
        }
    }

    /// The open playlist, unless it is being changed already.
    fn to_change(&self) -> Option<i64> {
        let window = self.window.upgrade()?;
        if window.global::<Catalogue>().get_change() == ChangeState::Telling {
            return None;
        }
        match self.inside.borrow().last() {
            Some(Inside {
                what: What::Playlist(id),
                editable: true,
                ..
            }) => Some(*id),
            _ => None,
        }
    }

    fn take_out(&self, row: u32) {
        let named = (self.list.borrow().as_ref()).and_then(|list| list.named(row));
        let track = named.and_then(|(_, data)| track_of(&data.key));
        if let (Some(id), Some(track)) = (self.to_change(), track) {
            // The list is read again once it is stored.
            self.change(id, self.core.take_from_playlist(id, row, track), |_| ());
        }
    }

    fn rename(&self, name: &str) {
        let name = name.trim().to_owned();
        if let (Some(id), false) = (self.to_change(), name.is_empty()) {
            let renamed = self.core.rename_playlist(id, name.clone());
            self.change(id, renamed, move |me| {
                if let Some(last) = me.inside.borrow_mut().last_mut() {
                    last.title = name.as_str().into();
                }
                if let Some(window) = me.window.upgrade() {
                    window.global::<Catalogue>().set_inside_title(name.into());
                }
            });
        }
    }

    fn set_public(&self, public: bool) {
        if let Some(id) = self.to_change() {
            let asked = self.core.set_playlist_public(id, public);
            self.change(id, asked, move |me| {
                let now = if public {
                    Visibility::Everyone
                } else {
                    Visibility::OnlyMe
                };
                if let Some(last) = me.inside.borrow_mut().last_mut() {
                    last.visibility = now;
                }
                if let Some(window) = me.window.upgrade() {
                    window.global::<Catalogue>().set_visibility(now);
                }
            });
        }
    }

    fn delete(&self) {
        if let Some(id) = self.to_change() {
            self.change(id, self.core.delete_playlist(id), |me| {
                if let Some(window) = me.window.upgrade() {
                    let depth = me.inside.borrow().len();
                    let section = window.global::<Sections>().get_current();
                    me.leave(section, depth.saturating_sub(1));
                }
            });
        }
    }

    /// Waits for a change to the open playlist. What follows only happens if it is still open then.
    fn change(
        &self,
        id: i64,
        asked: impl Future<Output = Result<(), RoveError>> + 'static,
        then: impl FnOnce(&Self) + 'static,
    ) {
        let set = |me: &Self, state| {
            if let Some(window) = me.window.upgrade() {
                window.global::<Catalogue>().set_change(state);
            }
        };
        set(self, ChangeState::Telling);
        let me = self.me.clone();
        (self.spawn)(Box::pin(async move {
            let done = asked.await;
            if let Err(error) = &done {
                tracing::error!(%error, "a playlist was not changed");
            }
            let Some(me) = me.upgrade() else {
                return;
            };
            let open = matches!(me.inside.borrow().last(), Some(Inside { what: What::Playlist(now), .. }) if *now == id);
            if open {
                set(
                    &me,
                    if done.is_ok() {
                        ChangeState::None
                    } else {
                        ChangeState::Failed
                    },
                );
                if done.is_ok() {
                    then(&me);
                }
            }
        }));
    }

    /// Goes back until only so many things are open.
    fn leave(&self, section: Section, depth: usize) {
        let mut inside = self.inside.borrow().clone();
        let left = inside.get(depth).map_or(-1, |inside| inside.row);
        inside.truncate(depth);
        self.show(section, inside, left);
    }

    /// Opens the list of a section, if it has one, or what was opened in it. It starts at the row `start`, or at the
    /// top if that is -1.
    fn show(&self, section: Section, inside: Vec<Inside>, start: i32) {
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let kind = match inside.last() {
            Some(inside) => Some(inside.what.view()),
            None => kind(section),
        };
        let Some(kind) = kind else {
            self.set_list(None, Vec::new());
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
                    let named_by = me.window.clone();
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
                        Box::new(move |mix| {
                            let window = named_by.upgrade();
                            window
                                .map_or_else(Default::default, |window| mixes::words(&window, mix))
                        }),
                    );
                    if let Some(window) = me.window.upgrade() {
                        let catalogue = window.global::<Catalogue>();
                        catalogue.set_shown(rows_of(kind));
                        catalogue.set_start_row(start);
                    }
                    me.set_list(Some(rows), inside);
                }
                Err(error) => {
                    tracing::error!(%error, "a list could not be opened");
                    me.set_list(None, Vec::new());
                }
            }
            if let Some(window) = me.window.upgrade() {
                window.global::<Catalogue>().set_listed(section);
            }
        }));
    }

    fn set_list(&self, list: Option<Rc<PagedRows>>, inside: Vec<Inside>) {
        if let Some(window) = self.window.upgrade() {
            let catalogue = window.global::<Catalogue>();
            catalogue.set_depth(i32::try_from(inside.len()).unwrap_or(i32::MAX));
            let title = |from: Option<&Inside>| from.map(|one| one.title.clone());
            catalogue.set_inside_title(title(inside.last()).unwrap_or_default());
            let detail = inside.last().map(|one| one.detail.clone());
            catalogue.set_inside_detail(detail.unwrap_or_default());
            catalogue.set_can_change(inside.last().is_some_and(|one| one.editable));
            let visibility = inside.last().map(|one| one.visibility);
            catalogue.set_visibility(visibility.unwrap_or_default());
            catalogue.set_change(ChangeState::None);
            catalogue.set_downloads(Downloads::default());
            catalogue.set_outside_title(title(inside.iter().rev().nth(1)).unwrap_or_default());
            let rows = list.clone().map_or_else(ModelRc::default, ModelRc::from);
            catalogue.set_rows(rows);
        }
        self.inside.replace(inside);
        self.list.replace(list);
        self.show_downloads();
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
