//! Home, the narrow sidebar and the buttons of the player bar.

use std::time::Instant;

use super::subsonic::{Server, USER};
use super::*;
use crate::ui::{Catalogue, Home, Player, Servers};

fn click(window: &MainWindow, label: &str) {
    ElementHandle::find_by_accessible_label(window, label)
        .next()
        .unwrap_or_else(|| panic!("no {label}"))
        .invoke_accessible_default_action();
    settle();
}

/// Adds a server with one album of two songs and goes back to Home.
fn with_server(window: &MainWindow, server: &Server) {
    let servers = window.global::<Servers>();
    servers.set_address(server.url.as_str().into());
    servers.set_user(USER.into());
    servers.set_password("pw-canary".into());
    servers.invoke_add();
    settle();
    window.global::<Catalogue>().invoke_changed();
    settle();
}

fn wait_for_sound(window: &Running) {
    let start = Instant::now();
    while window.core().now_playing().is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "nothing plays");
        std::thread::sleep(Duration::from_millis(5));
    }
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
    settle();
}

#[test]
fn home_shows_new_albums_opens_and_plays_them() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    let window = open();
    assert!(has_label(&window, "No music yet"));
    with_server(&window, &server);

    assert_eq!(screen(&window), "Home");
    assert!(has_label(&window, "New in your library"));
    assert!(
        !has_label(&window, "Your favourites"),
        "an empty shelf is left out"
    );
    window.global::<Home>().invoke_play_album(0);
    settle();
    wait_for_sound(&window);
    assert_eq!(window.core().now_playing().unwrap().title, "Song 0");

    click(&window, "Night Drive, Mara Voss");
    settle();
    assert_eq!(
        window.global::<Sections>().get_current(),
        Section::Albums,
        "an album opens in its own section"
    );
    assert!(has_label(&window, "Back to Albums"));
}

#[test]
fn a_new_favourite_is_on_home_when_it_is_opened_again() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    let window = open();
    with_server(&window, &server);
    let go = |section| {
        window.global::<Sections>().set_current(section);
        settle();
        settle();
    };
    go(Section::Songs);
    let song = window.global::<Catalogue>().get_rows().row_data(1).unwrap();
    window
        .global::<Catalogue>()
        .invoke_set_favourite(song.key, true);
    settle();
    go(Section::Home);
    assert!(has_label(&window, "Your favourites"));
    let favourites = window.global::<Home>().get_favourites();
    assert_eq!(favourites.row_count(), 1);
    assert_eq!(favourites.row_data(0).unwrap().title, song.title);
}

#[test]
fn a_shelf_is_used_with_the_arrow_keys() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    let window = open();
    with_server(&window, &server);
    // The sidebar, "All albums", the shelf.
    for _ in 0..3 {
        press(&window, Key::Tab);
    }
    press(&window, Key::RightArrow);
    press(&window, Key::Return);
    settle();
    assert!(has_label(&window, "Back to Albums"));
}

#[test]
fn a_narrow_window_has_a_sidebar_of_icons_with_the_same_names() {
    let window = open();
    let before = labels(&with_role(&window, AccessibleRole::ListItem));
    window
        .window()
        .set_size(slint::LogicalSize::new(720.0, 900.0));
    settle();
    assert_eq!(
        labels(&with_role(&window, AccessibleRole::ListItem)),
        before
    );
    click(&window, "Songs");
    assert_eq!(screen(&window), "Songs");
}

#[test]
fn mute_gives_the_volume_back() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    let window = open();
    with_server(&window, &server);
    window.global::<Home>().invoke_play_album(0);
    settle();
    wait_for_sound(&window);
    let player = window.global::<Player>();
    player.set_volume(0.6);
    player.invoke_set_volume(0.6);
    click(&window, "Mute");
    assert_eq!((player.get_volume(), window.core().volume()), (0.0, 0.0));
    click(&window, "Unmute");
    assert_eq!((player.get_volume(), window.core().volume()), (0.6, 0.6));
}
