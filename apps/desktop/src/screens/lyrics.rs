//! The lyrics of what is playing. They are asked for while they are shown.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rove_app::NowPlaying;
use rove_types::Lyrics as Version;
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel, Weak};

use super::Spawn;
use super::rows::{track_key, track_of};
use crate::core::Core;
use crate::ui::{Lyrics, LyricsState, MainWindow};

pub struct LyricsView {
    window: Weak<MainWindow>,
    core: Rc<Core>,
    spawn: Spawn,
    /// The track whose lyrics are there or on their way.
    key: RefCell<SharedString>,
    /// When each line begins. Empty if that is not known.
    starts: RefCell<Vec<u64>>,
    was_open: Cell<bool>,
}

pub fn connect(window: &MainWindow, core: &Rc<Core>, spawn: Spawn) -> Rc<LyricsView> {
    let view = Rc::new(LyricsView {
        window: window.as_weak(),
        core: Rc::clone(core),
        spawn,
        key: RefCell::default(),
        starts: RefCell::default(),
        was_open: Cell::new(false),
    });
    let lyrics = window.global::<Lyrics>();
    let weak = Rc::downgrade(&view);
    lyrics.on_go_to(move |line| {
        if let (Some(view), Ok(line)) = (weak.upgrade(), usize::try_from(line))
            && let Some(start) = view.starts.borrow().get(line)
        {
            view.core.seek_ms(*start);
        }
    });
    let weak = Rc::downgrade(&view);
    lyrics.on_try_again(move || {
        if let Some(view) = weak.upgrade() {
            view.key.take();
        }
    });
    view
}

impl LyricsView {
    /// To be called often while something plays.
    pub fn follow(self: &Rc<Self>, now: Option<&NowPlaying>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let lyrics = window.global::<Lyrics>();
        let was_open = self.was_open.replace(lyrics.get_open());
        let Some(now) = now.filter(|_| lyrics.get_open()) else {
            return;
        };
        let key = SharedString::from(track_key(&now.source, &now.remote_id));
        if *self.key.borrow() != key {
            self.ask(&lyrics, key);
        } else if !was_open {
            // The list scrolls to a line when it becomes the current one, and it has only just appeared.
            lyrics.set_current(-1);
        } else {
            let past = (self.starts.borrow()).partition_point(|start| *start <= now.position_ms);
            lyrics.set_current(i32::try_from(past).unwrap_or(i32::MAX) - 1);
        }
    }

    fn ask(self: &Rc<Self>, lyrics: &Lyrics<'_>, key: SharedString) {
        self.show(lyrics, LyricsState::Loading, None);
        self.key.replace(key.clone());
        let Some(track) = track_of(&key) else {
            self.show(lyrics, LyricsState::Missing, None);
            return;
        };
        let asked = self.core.lyrics(track);
        let view = Rc::downgrade(self);
        (self.spawn)(Box::pin(async move {
            let answer = asked.await;
            let Some(view) = view.upgrade() else {
                return;
            };
            // Another track may have begun meanwhile.
            let (true, Some(window)) = (*view.key.borrow() == key, view.window.upgrade()) else {
                return;
            };
            let lyrics = window.global::<Lyrics>();
            match answer.map(best) {
                Ok(Some(found)) => view.show(&lyrics, LyricsState::Ready, Some(found)),
                Ok(None) => view.show(&lyrics, LyricsState::Missing, None),
                Err(error) => {
                    tracing::warn!(%error, "the lyrics could not be read");
                    view.show(&lyrics, LyricsState::Failed, None);
                }
            }
        }));
    }

    fn show(&self, lyrics: &Lyrics<'_>, state: LyricsState, found: Option<Version>) {
        let lines = found.map(|found| found.lines).unwrap_or_default();
        let starts: Vec<_> = lines.iter().filter_map(|line| line.start_ms).collect();
        lyrics.set_timed(!starts.is_empty());
        lyrics.set_current(-1);
        let lines: Vec<SharedString> = lines.into_iter().map(|line| line.text.into()).collect();
        lyrics.set_lines(ModelRc::new(VecModel::from(lines)));
        lyrics.set_state(state);
        self.starts.replace(starts);
    }
}

/// The first one with times, or else the first.
fn best(mut versions: Vec<Version>) -> Option<Version> {
    let at = versions.iter().position(|version| version.synced);
    (!versions.is_empty()).then(|| versions.swap_remove(at.unwrap_or(0)))
}
