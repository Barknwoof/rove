//! The bar that says what is playing, and adding folders of music.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use rove_app::{
    AlbumOrder, Change, PlayFrom, PlayProblem, RateChange, Repeat, Signal, TrackOrder, Verdict,
};
use slint::{ComponentHandle as _, ModelRc, Timer, TimerMode, VecModel, Weak};

use super::Spawn;
use super::covers::Covers;
use super::library::song_order;
use super::rows::{duration, track_key, track_of};
use crate::core::Core;
use crate::ui::{
    Choice, FolderState, MainWindow, PlayTrouble, Player, RepeatMode, Sections, SignalVerdict,
};

/// How often the bar is brought up to date.
const TICK: Duration = Duration::from_millis(200);
/// Every how many ticks the place in the queue is stored, so that little of it is lost if the program is killed.
const SAVE_EVERY: u32 = 25;
/// After how many ticks without sound the bar says that it waits. Most tracks start sooner.
const PATIENT: u32 = 5;

/// Connects the bar. It is brought up to date for as long as the returned timer lives.
pub fn connect(window: &MainWindow, core: &Rc<Core>, covers: &Rc<Covers>, spawn: Spawn) -> Timer {
    let player = window.global::<Player>();

    let weak = window.as_weak();
    let shared = Rc::clone(core);
    player.on_add_folder(move || add_folder(&weak, &shared, spawn));

    let shared = Rc::clone(core);
    let weak = window.as_weak();
    player.on_play_song(move |row| {
        let section = weak
            .upgrade()
            .map(|window| window.global::<Sections>().get_current());
        let order = section.and_then(song_order).unwrap_or(TrackOrder::Title);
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

    player.set_volume(core.volume());
    devices(window, core, spawn);
    rate_change(window, core, spawn);
    reports(window, core, spawn);
    order(window, core, spawn);
    rescan(window, core, spawn);

    let timer = Timer::default();
    let weak = window.as_weak();
    let shared = Rc::clone(core);
    let pictures = Rc::clone(covers);
    let (mut ticks, mut waited) = (0, 0);
    timer.start(TimerMode::Repeated, TICK, move || {
        if let Some(window) = weak.upgrade() {
            let player = window.global::<Player>();
            let before = player.get_playing_key();
            show(&player, &shared, &pictures);
            if player.get_playing_key() != before {
                show_favourite(&window, &shared, spawn);
            }
            let waiting = shared
                .now_playing()
                .is_some_and(|now| now.waiting && !now.paused);
            waited = if waiting { waited + 1 } else { 0 };
            player.set_waiting(waited >= PATIENT);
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
    show(&window.global::<Player>(), core, covers);
    show_favourite(window, core, spawn);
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
        watch(&core).await;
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

/// Fills the list of sound devices and connects choosing one.
fn devices(window: &MainWindow, core: &Rc<Core>, spawn: Spawn) {
    let ids: Rc<RefCell<Vec<String>>> = Rc::default();
    let shared = Rc::clone(core);
    let known = Rc::clone(&ids);
    let weak = window.as_weak();
    window.global::<Player>().on_choose_device(move |index| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        window.global::<Player>().set_device_current(index);
        // The first is the system's default, which has no id.
        let id = usize::try_from(index - 1)
            .ok()
            .and_then(|at| known.borrow().get(at).cloned());
        let stored = shared.set_output_device(id);
        spawn(Box::pin(async move {
            if let Err(error) = stored.await {
                tracing::error!(%error, "the chosen device was not stored");
            }
        }));
    });

    let read = core.sound_devices();
    let window = window.as_weak();
    spawn(Box::pin(async move {
        let read = read.await;
        let Some(window) = window.upgrade() else {
            return;
        };
        let Ok((found, chosen)) = read else {
            return;
        };
        let default = window.global::<Player>().invoke_default_device_name();
        let names = std::iter::once(default).chain(found.iter().map(|d| d.name.as_str().into()));
        let choices: Vec<Choice> = names
            .map(|label| Choice {
                label,
                ..Choice::default()
            })
            .collect();
        // A chosen device that is not there now is played on the default, and shown as that.
        let current = found
            .iter()
            .position(|device| Some(&device.id) == chosen.as_ref())
            .map_or(0, |at| at + 1);
        *ids.borrow_mut() = found.into_iter().map(|device| device.id).collect();
        let player = window.global::<Player>();
        player.set_devices(ModelRc::new(VecModel::from(choices)));
        player.set_device_current(i32::try_from(current).unwrap_or(0));
    }));
}

/// Connects the choice of what happens when the sample rate changes.
fn rate_change(window: &MainWindow, core: &Rc<Core>, spawn: Spawn) {
    let player = window.global::<Player>();
    player.set_match_track(core.rate_change() == RateChange::MatchTrack);
    let weak = window.as_weak();
    let shared = Rc::clone(core);
    player.on_choose_match_track(move |matched| {
        if let Some(window) = weak.upgrade() {
            window.global::<Player>().set_match_track(matched);
        }
        let stored = shared.set_rate_change(if matched {
            RateChange::MatchTrack
        } else {
            RateChange::KeepStream
        });
        spawn(Box::pin(async move {
            if let Err(error) = stored.await {
                tracing::error!(%error, "what to do when the sample rate changes was not stored");
            }
        }));
    });
}

/// Connects the choice whether servers hear what was played.
fn reports(window: &MainWindow, core: &Rc<Core>, spawn: Spawn) {
    let player = window.global::<Player>();
    player.set_report_plays(core.report_plays());
    let weak = window.as_weak();
    let shared = Rc::clone(core);
    player.on_choose_report_plays(move |report| {
        if let Some(window) = weak.upgrade() {
            window.global::<Player>().set_report_plays(report);
        }
        let stored = shared.set_report_plays(report);
        spawn(Box::pin(async move {
            if let Err(error) = stored.await {
                tracing::error!(%error, "whether servers hear of plays was not stored");
            }
        }));
    });
}

/// Connects repeat and shuffle.
fn order(window: &MainWindow, core: &Rc<Core>, spawn: Spawn) {
    let player = window.global::<Player>();
    player.set_repeat(repeat_mode(core.repeat()));
    player.set_shuffled(core.shuffled());

    let weak = window.as_weak();
    let shared = Rc::clone(core);
    player.on_step_repeat(move || {
        let next = match shared.repeat() {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        };
        if let Some(window) = weak.upgrade() {
            window.global::<Player>().set_repeat(repeat_mode(next));
        }
        let stored = shared.set_repeat(next);
        spawn(Box::pin(async move {
            if let Err(error) = stored.await {
                tracing::error!(%error, "repeat was not stored");
            }
        }));
    });

    let weak = window.as_weak();
    let shared = Rc::clone(core);
    player.on_toggle_shuffle(move || {
        let shuffled = !shared.shuffled();
        if let Some(window) = weak.upgrade() {
            window.global::<Player>().set_shuffled(shuffled);
        }
        let stored = shared.set_shuffled(shuffled);
        spawn(Box::pin(async move {
            if let Err(error) = stored.await {
                tracing::error!(%error, "shuffle was not stored");
            }
        }));
    });
}

const fn repeat_mode(repeat: Repeat) -> RepeatMode {
    match repeat {
        Repeat::Off => RepeatMode::Off,
        Repeat::All => RepeatMode::All,
        Repeat::One => RepeatMode::One,
    }
}

async fn watch(core: &Core) {
    if let Err(error) = core.watch_folders().await {
        tracing::warn!(%error, "the folders are not watched");
    }
}

/// Reads the folders again, so that what changed while the program was closed is shown.
fn rescan(window: &MainWindow, core: &Rc<Core>, spawn: Spawn) {
    let player = window.global::<Player>();
    player.set_folder(FolderState::Reading);
    let read = core.rescan_music_folders();
    let window = window.as_weak();
    let core = Rc::clone(core);
    spawn(Box::pin(async move {
        let read = read.await;
        // Also after a failure, which may be of one folder among several.
        watch(&core).await;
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

pub(super) fn play(core: &Rc<Core>, spawn: Spawn, from: PlayFrom) {
    let asked = core.play(from);
    spawn(Box::pin(async move {
        if let Err(error) = asked.await {
            tracing::error!(%error, "nothing could be played");
        }
    }));
}

fn show(player: &Player<'_>, core: &Core, covers: &Covers) {
    let now = core.now_playing();
    player.set_active(now.is_some());
    let key = now
        .as_ref()
        .map(|now| track_key(&now.source, &now.remote_id));
    player.set_playing_key(key.unwrap_or_default().into());
    if let Some(now) = now {
        player.set_paused(now.paused);
        // Asked for at every tick, so it appears soon after it came.
        player.set_cover(covers.get(now.artwork.as_ref()));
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
    show_signal(player, core.signal());
    let (trouble, track) = match core.play_problem() {
        None => (PlayTrouble::None, String::new()),
        Some(PlayProblem::Track(title)) => (PlayTrouble::Track, title),
        Some(PlayProblem::Output(_)) => (PlayTrouble::Output, String::new()),
        Some(PlayProblem::DeviceLost) => (PlayTrouble::DeviceLost, String::new()),
        Some(PlayProblem::ServerAway) => (PlayTrouble::ServerAway, String::new()),
        Some(PlayProblem::ServerRefused) => (PlayTrouble::ServerRefused, String::new()),
    };
    player.set_trouble(trouble);
    player.set_trouble_track(track.into());
}

/// Whether what is playing is a favourite. To be asked after a change of the track or the library.
pub(super) fn show_favourite(window: &MainWindow, core: &Core, spawn: Spawn) {
    let player = window.global::<Player>();
    let key = player.get_playing_key();
    let Some(track) = track_of(&key) else {
        player.set_favourite(false);
        return;
    };
    let asked = core.is_favourite(track);
    let window = window.as_weak();
    spawn(Box::pin(async move {
        let (answer, Some(window)) = (asked.await, window.upgrade()) else {
            return;
        };
        let player = window.global::<Player>();
        // Another track may have begun meanwhile.
        if player.get_playing_key() == key {
            player.set_favourite(answer.unwrap_or(false));
        }
    }));
}

/// `44.1 kHz`
fn kilohertz(hz: u32) -> String {
    format!("{} kHz", f64::from(hz) / 1000.0)
}

fn show_signal(player: &Player<'_>, signal: Option<Signal>) {
    let Some(signal) = signal else {
        player.set_verdict(SignalVerdict::None);
        return;
    };
    // A server does not always say which codec a file has.
    let codec = Some(signal.codec.to_uppercase()).filter(|codec| !codec.is_empty());
    let bits = signal.bit_depth.map(|bits| format!("{bits}-bit"));
    let rate = signal.sample_rate_hz.map(kilohertz);
    let source: Vec<_> = [codec, bits, rate].into_iter().flatten().collect();
    player.set_source(source.join(" · ").into());
    player.set_device(signal.device.into());
    let (mut to, mut volume, mut bits, mut remixed) = (String::new(), false, 0, false);
    for change in &signal.path.changes {
        match change {
            Change::Resampled { to: rate, .. } => to = kilohertz(*rate),
            Change::Volume(_) => volume = true,
            Change::BitsReduced { to, .. } => bits = i32::from(*to),
            Change::Remixed => remixed = true,
        }
    }
    player.set_resampled_to(to.into());
    player.set_volume_applied(volume);
    player.set_bits_kept(bits);
    player.set_remixed(remixed);
    player.set_verdict(match signal.path.verdict() {
        Verdict::BitPerfect => SignalVerdict::BitPerfect,
        Verdict::LosslessOutputUnknown => SignalVerdict::OutputUnknown,
        Verdict::LosslessAltered => SignalVerdict::Altered,
        Verdict::Lossy => SignalVerdict::Lossy,
    });
}
