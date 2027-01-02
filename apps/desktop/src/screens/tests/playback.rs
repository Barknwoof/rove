//! Adding a folder and playing from the window.

use std::time::Instant;

use rove_app::{PcmMut, RateChange, Repeat};

use super::*;
use crate::ui::{Catalogue, FolderState, Player, RepeatMode, SignalVerdict};

/// Pulls from the device until the bar says `title`.
fn hear(window: &Running, title: &str) {
    let start = Instant::now();
    loop {
        if let Some(render) = window.speaker.0.lock().unwrap().as_mut() {
            render.render(PcmMut::I32(&mut [0; 64]));
        }
        // The bar is brought up to date by a timer.
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
        let player = window.global::<Player>();
        if player.get_active() && player.get_title() == title {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "no {title}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn press_button(window: &MainWindow, label: &str) {
    ElementHandle::find_by_accessible_label(window, label)
        .next()
        .unwrap_or_else(|| panic!("no {label}"))
        .invoke_accessible_default_action();
    settle();
}

#[test]
fn a_folder_is_added_and_a_song_played() {
    let music = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/local/tests/music");
    PICKED.set(Some(music));
    let window = open();
    assert!(!has_label(&window, "Pause"));

    window.global::<Sections>().set_current(Section::Songs);
    settle();
    press_button(&window, "Add a music folder");
    // What the core announces, which has no event loop to arrive on in a test.
    window.global::<Catalogue>().invoke_changed();
    settle();
    assert_eq!(window.global::<Player>().get_folder(), FolderState::Idle);
    // One of the files is broken on purpose.
    assert!(has_label(
        &window,
        "1 file in your folder could not be read."
    ));
    assert_eq!(window.global::<Catalogue>().get_rows().row_count(), 3);

    // A list item is a row once the sidebar's fifteen are passed over.
    let rows = with_role(&window, AccessibleRole::ListItem);
    rows[15].invoke_accessible_default_action();
    settle();
    hear(&window, "First Light");
    let player = window.global::<Player>();
    assert_eq!(player.get_source(), "FLAC · 16-bit · 8 kHz");
    assert_eq!(player.get_device(), "Test speaker");
    assert_eq!(player.get_verdict(), SignalVerdict::OutputUnknown);
    assert_eq!(player.get_artist(), "The Examples");
    assert!(!player.get_paused());

    let playing = || -> Vec<_> {
        with_role(&window, AccessibleRole::ListItem)
            .into_iter()
            .filter(|row| row.accessible_description().is_some_and(|d| d == "Playing"))
            .filter_map(|row| row.accessible_label())
            .collect()
    };
    assert!(playing()[0].starts_with("First Light"), "{:?}", playing());

    press_button(&window, "Next");
    hear(&window, "Second Wind");
    // The mark moves with the music, not with what was clicked.
    assert_eq!(playing().len(), 1);
    assert!(playing()[0].starts_with("Second Wind"), "{:?}", playing());

    let volume = ElementHandle::find_by_accessible_label(&*window, "Volume")
        .next()
        .unwrap();
    volume.set_accessible_value("0.5");
    assert_eq!(window.global::<Player>().get_volume(), 0.5);
    volume.invoke_accessible_decrement_action();
    assert_eq!(volume.accessible_value().unwrap(), "0.45");
    assert_eq!(window.core().volume(), 0.45);

    press_button(&window, "Pause");
    let start = Instant::now();
    while !window.global::<Player>().get_paused() {
        assert!(start.elapsed() < Duration::from_secs(10), "no pause");
        std::thread::sleep(Duration::from_millis(1));
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
    }
    assert!(has_label(&window, "Play"));
}

#[test]
fn a_folder_that_cannot_be_read_is_said_and_not_kept() {
    let folder = tempfile::tempdir().unwrap();
    PICKED.set(Some(folder.path().join("gone")));
    let window = open();
    press_button(&window, "Add a music folder");
    assert!(has_label(&window, "That folder could not be read."));
    assert!(window.core().rove().sources().unwrap().is_empty());
}

#[test]
fn the_last_queue_is_back_after_a_restart() {
    let music = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/local/tests/music");
    PICKED.set(Some(music));
    let folder = Rc::new(tempfile::tempdir().unwrap());
    let window = open_in(&folder);
    window.global::<Sections>().set_current(Section::Songs);
    settle();
    press_button(&window, "Add a music folder");
    window.global::<Catalogue>().invoke_changed();
    settle();
    with_role(&window, AccessibleRole::ListItem)[16].invoke_accessible_default_action();
    settle();
    hear(&window, "Second Wind");
    drop(window);

    let window = open_in(&folder);
    let start = Instant::now();
    while !window.global::<Player>().get_active() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "nothing came back"
        );
        std::thread::sleep(Duration::from_millis(1));
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
    }
    let player = window.global::<Player>();
    assert_eq!(player.get_title(), "Second Wind");
    assert!(player.get_paused());
    press_button(&window, "Play");
    hear(&window, "Second Wind");
}

#[test]
fn a_sound_device_can_be_chosen_in_the_settings() {
    let folder = Rc::new(tempfile::tempdir().unwrap());
    let window = open_in(&folder);
    window.global::<Sections>().set_current(Section::Settings);
    settle();
    assert!(has_label(&window, "System default"));
    press_button(&window, "Headphones");
    assert_eq!(window.global::<Player>().get_device_current(), 1);
    drop(window);
    let window = open_in(&folder);
    assert_eq!(window.global::<Player>().get_device_current(), 1);
}

#[test]
fn match_track_can_be_chosen_in_the_settings_and_is_kept() {
    let folder = Rc::new(tempfile::tempdir().unwrap());
    let window = open_in(&folder);
    window.global::<Sections>().set_current(Section::Settings);
    settle();
    assert!(!window.global::<Player>().get_match_track());
    press_button(&window, "Match track");
    assert!(window.global::<Player>().get_match_track());
    drop(window);

    let window = open_in(&folder);
    assert!(window.global::<Player>().get_match_track());
    assert_eq!(window.core().rate_change(), RateChange::MatchTrack);
    window.global::<Sections>().set_current(Section::Settings);
    settle();
    press_button(&window, "Keep stream");
    assert_eq!(window.core().rate_change(), RateChange::KeepStream);
}

#[test]
fn repeat_and_shuffle_are_buttons_and_are_kept() {
    let music = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/local/tests/music");
    PICKED.set(Some(music));
    let folder = Rc::new(tempfile::tempdir().unwrap());
    let window = open_in(&folder);
    window.global::<Sections>().set_current(Section::Songs);
    settle();
    press_button(&window, "Add a music folder");
    window.global::<Catalogue>().invoke_changed();
    settle();
    with_role(&window, AccessibleRole::ListItem)[15].invoke_accessible_default_action();
    settle();
    hear(&window, "First Light");

    press_button(&window, "Repeat");
    assert_eq!(window.core().repeat(), Repeat::All);
    press_button(&window, "Repeat all");
    assert_eq!(window.core().repeat(), Repeat::One);
    press_button(&window, "Repeat one");
    assert_eq!(window.core().repeat(), Repeat::Off);
    press_button(&window, "Repeat");
    press_button(&window, "Shuffle");
    assert!(window.core().shuffled());
    drop(window);

    let window = open_in(&folder);
    let player = window.global::<Player>();
    assert_eq!(player.get_repeat(), RepeatMode::All);
    assert!(player.get_shuffled());
    assert_eq!(window.core().repeat(), Repeat::All);
}
