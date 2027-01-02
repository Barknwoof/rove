//! The shelves on Home.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use rove_app::{AlbumOrder, PageAnswer, PlayFrom, TrackOrder, ViewKind};
use rove_types::RoveError;
use slint::{ComponentHandle as _, Model, ModelNotify, ModelRc, ModelTracker};

use super::covers::{Covers, Size};
use super::library::{Library, What};
use super::rows::{Row, row_data};
use super::{Spawn, player};
use crate::core::Core;
use crate::ui::{Home, MainWindow, RowData, Section, Sections};

/// The most tiles on a shelf. The whole list is one click away.
const LENGTH: u32 = 20;

/// A short list with covers for tiles.
pub(super) struct Tiles {
    rows: Vec<Row>,
    covers: Rc<Covers>,
    notify: ModelNotify,
}

impl Tiles {
    pub fn new(rows: Vec<Row>, covers: &Rc<Covers>) -> Rc<Self> {
        Rc::new(Self {
            rows,
            covers: Rc::clone(covers),
            notify: ModelNotify::default(),
        })
    }

    /// The row's id in the library and what it shows.
    pub fn named(&self, row: i32) -> Option<(i64, RowData)> {
        let row = usize::try_from(row).ok()?;
        Some((self.rows.get(row)?.id(), self.row_data(row)?))
    }

    pub fn show_again(&self) {
        for row in 0..self.rows.len() {
            self.notify.row_changed(row);
        }
    }
}

impl Model for Tiles {
    type Data = RowData;

    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn row_data(&self, row: usize) -> Option<RowData> {
        let row = self.rows.get(row)?.clone();
        Some(row.with_cover_of(&self.covers, Size::Tile))
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shelf {
    NewAlbums,
    Favourites,
    Playlists,
}

impl Shelf {
    const ALL: [Self; 3] = [Self::NewAlbums, Self::Favourites, Self::Playlists];

    const fn view(self) -> ViewKind {
        match self {
            Self::NewAlbums => ViewKind::Albums(AlbumOrder::RecentlyAdded),
            Self::Favourites => ViewKind::Tracks(TrackOrder::Favourites),
            Self::Playlists => ViewKind::Playlists,
        }
    }

    fn show(self, home: &Home<'_>, tiles: ModelRc<RowData>) {
        match self {
            Self::NewAlbums => home.set_new_albums(tiles),
            Self::Favourites => home.set_favourites(tiles),
            Self::Playlists => home.set_playlists(tiles),
        }
    }
}

pub struct HomeShelves {
    window: slint::Weak<MainWindow>,
    core: Rc<Core>,
    covers: Rc<Covers>,
    library: Rc<Library>,
    spawn: Spawn,
    shelves: RefCell<[Option<Rc<Tiles>>; Shelf::ALL.len()]>,
    /// One read runs at a time. A change meanwhile is read afterwards.
    busy: Cell<bool>,
    again: Cell<bool>,
    me: Weak<Self>,
}

impl HomeShelves {
    pub fn connect(
        window: &MainWindow,
        core: &Rc<Core>,
        covers: &Rc<Covers>,
        library: &Rc<Library>,
        spawn: Spawn,
    ) -> Rc<Self> {
        let shelves = Rc::new_cyclic(|me| Self {
            window: window.as_weak(),
            core: Rc::clone(core),
            covers: Rc::clone(covers),
            library: Rc::clone(library),
            spawn,
            shelves: RefCell::default(),
            busy: Cell::new(false),
            again: Cell::new(false),
            me: me.clone(),
        });
        let me = shelves.me.clone();
        covers.on_arrived(move || {
            if let Some(me) = me.upgrade().filter(|me| me.visible()) {
                for tiles in me.shelves.borrow().iter().flatten() {
                    tiles.show_again();
                }
            }
        });
        let home = window.global::<Home>();
        let on = |act: fn(&Self, i32)| {
            let me = shelves.me.clone();
            move |row| {
                if let Some(me) = me.upgrade() {
                    act(&me, row);
                }
            }
        };
        let refresh = on(|me, _| me.refresh());
        home.on_refresh(move || refresh(0));
        home.on_open_album(on(|me, row| me.open(Shelf::NewAlbums, What::Album, row)));
        home.on_open_playlist(on(|me, row| {
            me.open(Shelf::Playlists, What::Playlist, row);
        }));
        home.on_play_album(on(|me, row| {
            me.play(Shelf::NewAlbums, row, |id| PlayFrom::Album { id, row: 0 });
        }));
        home.on_play_playlist(on(|me, row| {
            me.play(Shelf::Playlists, row, |id| PlayFrom::Playlist {
                id,
                row: 0,
            });
        }));
        home.on_play_favourite(on(|me, row| {
            if let Ok(row) = u32::try_from(row) {
                let order = TrackOrder::Favourites;
                player::play(&me.core, me.spawn, PlayFrom::Songs { order, row });
            }
        }));
        shelves
    }

    fn visible(&self) -> bool {
        let window = self.window.upgrade();
        window.is_some_and(|window| window.global::<Sections>().get_current() == Section::Home)
    }

    fn named(&self, shelf: Shelf, row: i32) -> Option<(i64, RowData)> {
        self.shelves.borrow()[shelf as usize].as_ref()?.named(row)
    }

    fn open(&self, shelf: Shelf, what: fn(i64) -> What, row: i32) {
        if let Some((id, data)) = self.named(shelf, row) {
            self.library.visit(what(id), data);
        }
    }

    fn play(&self, shelf: Shelf, row: i32, from: fn(i64) -> PlayFrom) {
        if let Some((id, _)) = self.named(shelf, row) {
            player::play(&self.core, self.spawn, from(id));
        }
    }

    /// Reads every shelf again, if Home is showing. It is read anyway when it is opened.
    fn refresh(&self) {
        if !self.visible() {
            return;
        }
        if self.busy.replace(true) {
            self.again.set(true);
            return;
        }
        let me = self.me.clone();
        let core = Rc::clone(&self.core);
        (self.spawn)(Box::pin(async move {
            let mut failed = false;
            for shelf in Shelf::ALL {
                let rows = first_rows(&core, shelf.view()).await;
                let Some(me) = me.upgrade() else {
                    return;
                };
                match rows {
                    Ok(rows) => me.fill(shelf, rows),
                    Err(error) => {
                        tracing::error!(%error, "a shelf could not be read");
                        failed = true;
                    }
                }
            }
            let Some(me) = me.upgrade() else {
                return;
            };
            if let Some(window) = me.window.upgrade() {
                window.global::<Home>().set_failed(failed);
            }
            me.busy.set(false);
            if me.again.replace(false) {
                me.refresh();
            }
        }));
    }

    fn fill(&self, shelf: Shelf, rows: Vec<Row>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let tiles = Tiles::new(rows, &self.covers);
        shelf.show(&window.global::<Home>(), ModelRc::from(Rc::clone(&tiles)));
        self.shelves.borrow_mut()[shelf as usize] = Some(tiles);
    }
}

/// The beginning of a list.
async fn first_rows(core: &Core, kind: ViewKind) -> Result<Vec<Row>, RoveError> {
    let view = core.open_view(kind).await?;
    let mut answer = core.page(view.id, view.version, 0, LENGTH).await;
    // It changed in between. Once more is enough: each change also asks for a new read.
    if let Ok(PageAnswer::Stale { version }) = answer {
        answer = core.page(view.id, version, 0, LENGTH).await;
    }
    core.close_view(view.id);
    Ok(match answer? {
        PageAnswer::Page(page) => row_data(page.rows),
        PageAnswer::Stale { .. } => Vec::new(),
    })
}
