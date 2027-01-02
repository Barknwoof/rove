//! Adding a song to a playlist.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::{Rc, Weak};
use std::time::Duration;

use rove_app::PlaylistRow;
use rove_types::{ItemKey, RoveError};
use slint::{ComponentHandle as _, ModelNotify, ModelRc, SharedString, Timer, TimerMode};

use super::covers::Covers;
use super::rows::{FoundRows, track_of};
use super::{Spawn, rows};
use crate::core::Core;
use crate::ui::{MainWindow, Picker, PickerState};

/// How long the window says where the song went.
const TOLD: Duration = Duration::from_secs(5);

pub struct PlaylistPicker {
    window: slint::Weak<MainWindow>,
    core: Rc<Core>,
    covers: Rc<Covers>,
    spawn: Spawn,
    track: RefCell<Option<ItemKey>>,
    all: RefCell<Vec<PlaylistRow>>,
    /// The id and the name of each row that is shown.
    shown: RefCell<Vec<(i64, SharedString)>>,
    rows: RefCell<Option<Rc<FoundRows>>>,
    /// Counts the times it was opened, so that a late answer is not taken for a new one.
    turn: Cell<u64>,
    told: Timer,
    me: Weak<Self>,
}

impl PlaylistPicker {
    pub fn connect(
        window: &MainWindow,
        core: &Rc<Core>,
        covers: &Rc<Covers>,
        spawn: Spawn,
    ) -> Rc<Self> {
        let picker = Rc::new_cyclic(|me| Self {
            window: window.as_weak(),
            core: Rc::clone(core),
            covers: Rc::clone(covers),
            spawn,
            track: RefCell::default(),
            all: RefCell::default(),
            shown: RefCell::default(),
            rows: RefCell::default(),
            turn: Cell::new(0),
            told: Timer::default(),
            me: me.clone(),
        });
        let me = picker.me.clone();
        covers.on_arrived(move || {
            let rows = me.upgrade().and_then(|picker| picker.rows.borrow().clone());
            if let Some(rows) = rows {
                rows.show_again();
            }
        });
        let global = window.global::<Picker>();
        let me = picker.me.clone();
        global.on_pick(move |key, title| {
            if let (Some(picker), Some(track)) = (me.upgrade(), track_of(&key)) {
                picker.open(track, title);
            }
        });
        let me = picker.me.clone();
        global.on_look(move || {
            if let Some(picker) = me.upgrade() {
                picker.show();
            }
        });
        let me = picker.me.clone();
        global.on_choose(move |row| {
            let (Some(picker), Ok(row)) = (me.upgrade(), usize::try_from(row)) else {
                return;
            };
            let chosen = picker.shown.borrow().get(row).cloned();
            let track = picker.track.borrow().clone();
            if let (Some((id, name)), Some(track)) = (chosen, track) {
                let added = picker.core.add_to_playlist(id, track);
                picker.finish(name, async move { added.await.map(|()| true) });
            }
        });
        let me = picker.me.clone();
        global.on_make(move || {
            let Some(picker) = me.upgrade() else {
                return;
            };
            let window = picker.window.upgrade();
            let Some(window) = window else {
                return;
            };
            let wanted = window.global::<Picker>();
            let name = wanted.get_text().trim().to_owned();
            let public = wanted.get_public();
            let track = picker.track.borrow().clone();
            if let (false, Some(track)) = (name.is_empty(), track) {
                let made = picker.core.create_playlist(name.clone(), public, track);
                picker.finish(name.into(), async move {
                    let made = made.await?;
                    Ok(made.public.is_none_or(|now| now == public))
                });
            }
        });
        picker
    }

    fn open(&self, track: ItemKey, title: SharedString) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let source = track.source.clone();
        self.track.replace(Some(track));
        self.all.take();
        let picker = window.global::<Picker>();
        picker.set_song(title);
        picker.set_text(SharedString::default());
        picker.set_public(false);
        picker.set_state(PickerState::Loading);
        self.show();
        picker.set_open(true);
        let read = self.core.playlists_for(source);
        let me = self.me.clone();
        (self.spawn)(Box::pin(async move {
            let read = read.await;
            let Some(me) = me.upgrade().filter(|me| me.turn.get() == turn) else {
                return;
            };
            let state = match read {
                Ok(Some(all)) => {
                    me.all.replace(all);
                    me.show();
                    PickerState::Choosing
                }
                Ok(None) => PickerState::Impossible,
                Err(error) => {
                    tracing::error!(%error, "the playlists could not be read");
                    PickerState::Failed
                }
            };
            me.set_state(state);
        }));
    }

    fn set_state(&self, state: PickerState) {
        if let Some(window) = self.window.upgrade() {
            window.global::<Picker>().set_state(state);
        }
    }

    /// Shows the playlists whose names have the text in them.
    fn show(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let picker = window.global::<Picker>();
        let wanted = picker.get_text().trim().to_lowercase();
        let all = self.all.borrow();
        let found = all
            .iter()
            .filter(|row| row.name.to_lowercase().contains(&wanted));
        let found: Vec<_> = found.cloned().collect();
        let names = found.iter().map(|row| (row.id, row.name.as_str().into()));
        self.shown.replace(names.collect());
        let rows = Rc::new(FoundRows {
            rows: found.into_iter().map(rows::playlist).collect(),
            covers: Rc::clone(&self.covers),
            notify: ModelNotify::default(),
        });
        picker.set_rows(ModelRc::from(Rc::clone(&rows)));
        self.rows.replace(Some(rows));
    }

    /// `done` tells whether the playlist is as private or public as asked.
    fn finish(
        &self,
        name: SharedString,
        done: impl Future<Output = Result<bool, RoveError>> + 'static,
    ) {
        let turn = self.turn.get();
        self.set_state(PickerState::Adding);
        let me = self.me.clone();
        (self.spawn)(Box::pin(async move {
            let done = done.await;
            let Some(me) = me.upgrade() else {
                return;
            };
            match done {
                Ok(as_asked) => me.tell(name, as_asked, turn),
                Err(error) => {
                    tracing::error!(%error, "a song was not added to a playlist");
                    if let (true, Some(window)) = (me.turn.get() == turn, me.window.upgrade()) {
                        let picker = window.global::<Picker>();
                        picker.set_state(PickerState::Failed);
                        // Also if it was closed meanwhile, or nobody would know.
                        picker.set_open(true);
                    }
                }
            }
        }));
    }

    fn tell(&self, name: SharedString, as_asked: bool, turn: u64) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let picker = window.global::<Picker>();
        // It may be open for another song by now.
        if self.turn.get() == turn {
            picker.set_open(false);
        }
        picker.set_other_visibility(!as_asked);
        picker.set_added_to(name);
        let window = self.window.clone();
        self.told.start(TimerMode::SingleShot, TOLD, move || {
            if let Some(window) = window.upgrade() {
                window
                    .global::<Picker>()
                    .set_added_to(SharedString::default());
            }
        });
    }
}
