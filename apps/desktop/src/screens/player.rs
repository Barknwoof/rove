//! The bar that says what is playing, and adding folders of music.

use std::rc::Rc;
use std::time::Duration;

use rove_app::{AlbumOrder, PlayFrom, PlayProblem, TrackOrder};
use slint::{ComponentHandle as _, Timer, TimerMode, Weak};

use super::Spawn;
use super::rows::duration;
use crate::core::Core;
use crate::ui::{FolderState, MainWindow, PlayTrouble, Player};

/// How often the bar is brought up to date.
const TICK: Duration = Duration::from_millis(200);
/// Every how many ticks the place in the queue is stored, so that little of it is lost if the program is killed.
const SAVE_EVERY: u32 = 25;

/// Connects the bar. It is brought up to date for as long as the returned timer lives.
pub fn connect(window: &MainWindow, core: &Rc<Core>, spawn: Spawn) -> Timer {
    let player = window.global::<Player>();

    let weak = window.as_weak();
    let shared = Rc::clone(core);
    player.on_add_folder(move || add_folder(&weak, &shared, spawn));

    let shared = Rc::clone(core);
    player.on_play_song(move |row| {
        let order = TrackOrder::Title;
        if let Ok(row) = u32::try_from(row) {
            play(&shared, spawn, PlayFrom::Songs { order, row });
        }
    });
    let shared = Rc::clone(core);
    player.on_play_album(move |row| {
        let order = AlbumOrder::Artist;
        if let Ok(row) = u32::try_from(row) {
            play(&shared, spawn, PlayFrom::Albums { order, row });
        }
    });

    let shared = Rc::clone(core);
    player.on_toggle(move || shared.toggle_pause());
    let shared = Rc::clone(core);
    player.on_next(move || shared.next());
    let shared = Rc::clone(core);
    player.on_previous(move || shared.previous());
    let shared = Rc::clone(core);
    player.on_set_volume(move |volume| shared.set_volume(volume));
    let shared = Rc::clone(core);
    player.on_seek(move |position| {
        if let Some(now) = shared.now_playing() {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss,
                reason = "a place in a track, between 0 and its length"
            )]
            let at = (f64::from(position.clamp(0.0, 1.0)) * now.duration_ms as f64) as u64;
            shared.seek_ms(at);
        }
    });

    rescan(window, core, spawn);

    let timer = Timer::default();
    let weak = window.as_weak();
    let shared = Rc::clone(core);
    let mut ticks = 0;
    timer.start(TimerMode::Repeated, TICK, move || {
        if let Some(window) = weak.upgrade() {
            show(&window.global::<Player>(), &shared);
        }
        ticks = (ticks + 1) % SAVE_EVERY;
        if ticks == 0 {
            let saved = shared.save_place();
            spawn(Box::pin(async move {
                if let Err(error) = saved.await {
                    tracing::warn!(%error, "the place in the queue was not stored");
                }
            }));
        }
    });
    // What the last run left, without waiting for the first tick.
    show(&window.global::<Player>(), core);
    timer
}

fn add_folder(window: &Weak<MainWindow>, core: &Rc<Core>, spawn: Spawn) {
    // One at a time, so that one folder cannot become two sources.
    let busy = window
        .upgrade()
        .is_none_or(|window| window.global::<Player>().get_folder() == FolderState::Reading);
    if busy {
        return;
    }
    let chosen = core.pick_folder();
    let core = Rc::clone(core);
    let window = window.clone();
    spawn(Box::pin(async move {
        let Some(folder) = chosen.await else {
            return;
        };
        if let Some(window) = window.upgrade() {
            window.global::<Player>().set_folder(FolderState::Reading);
        }
        let read = core.add_music_folder(folder).await;
        let Some(window) = window.upgrade() else {
            return;
        };
        let player = window.global::<Player>();
        match read {
            Ok(scan) => {
                player.set_unreadable(i32::try_from(scan.unreadable).unwrap_or(i32::MAX));
                player.set_folder(FolderState::Idle);
            }
            Err(error) => {
                tracing::error!(%error, "a folder could not be read");
                player.set_folder(FolderState::Failed);
            }
        }
    }));
}

/// Reads the folders again, so that what changed while the program was closed is shown.
fn rescan(window: &MainWindow, core: &Rc<Core>, spawn: Spawn) {
    let player = window.global::<Player>();
    player.set_folder(FolderState::Reading);
    let read = core.rescan_music_folders();
    let window = window.as_weak();
    spawn(Box::pin(async move {
        let read = read.await;
        let Some(window) = window.upgrade() else {
            return;
        };
        let player = window.global::<Player>();
        match read {
            Ok(scan) => {
                player.set_unreadable(i32::try_from(scan.unreadable).unwrap_or(i32::MAX));
                player.set_folder(FolderState::Idle);
            }
            // The log says which. What is known of it stays.
            Err(_) => player.set_folder(FolderState::Failed),
        }
    }));
}

fn play(core: &Rc<Core>, spawn: Spawn, from: PlayFrom) {
    let asked = core.play(from);
    spawn(Box::pin(async move {
        if let Err(error) = asked.await {
            tracing::error!(%error, "nothing could be played");
        }
    }));
}

fn show(player: &Player<'_>, core: &Core) {
    let now = core.now_playing();
    player.set_active(now.is_some());
    if let Some(now) = now {
        player.set_paused(now.paused);
        player.set_title(now.title.into());
        player.set_artist(now.artist.into());
        let elapsed = duration(now.position_ms.min(now.duration_ms));
        // Nothing is written for no length, but a track that has just started is at the beginning.
        let elapsed = if elapsed.is_empty() {
            "0:00".to_owned()
        } else {
            elapsed
        };
        player.set_elapsed(elapsed.into());
        player.set_length(duration(now.duration_ms).into());
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "a share of the track, for a bar on screen"
        )]
        let progress = (now.position_ms as f64 / now.duration_ms.max(1) as f64).min(1.0) as f32;
        player.set_progress(progress);
    }
    let (trouble, track) = match core.play_problem() {
        None => (PlayTrouble::None, String::new()),
        Some(PlayProblem::Track(title)) => (PlayTrouble::Track, title),
        Some(PlayProblem::Output(_)) => (PlayTrouble::Output, String::new()),
        Some(PlayProblem::DeviceLost) => (PlayTrouble::DeviceLost, String::new()),
    };
    player.set_trouble(trouble);
    player.set_trouble_track(track.into());
}
