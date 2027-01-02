//! Adding, reading and removing a music server.

use std::time::Instant;

use super::subsonic::{Server, USER};
use super::*;
use crate::ui::{Catalogue, PlayTrouble, Player, ServerState, ServerTrouble, Servers};

fn click(window: &MainWindow, label: &str) {
    ElementHandle::find_by_accessible_label(window, label)
        .next()
        .unwrap_or_else(|| panic!("no {label}"))
        .invoke_accessible_default_action();
    settle();
}

/// Fills in the form and sends it.
fn add(window: &MainWindow, address: &str) {
    window.global::<Sections>().set_current(Section::Servers);
    settle();
    let servers = window.global::<Servers>();
    servers.set_address(address.into());
    servers.set_user(USER.into());
    servers.set_password("pw-canary".into());
    click(window, "Add server");
}

#[test]
fn a_server_is_added_read_played_and_removed() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    let window = open();
    add(&window, &server.url);
    let servers = window.global::<Servers>();
    assert_eq!(servers.get_trouble(), ServerTrouble::None);
    assert_eq!(servers.get_password(), "", "the password does not stay");
    let row = servers.get_servers().row_data(0).unwrap();
    assert_eq!(
        (row.state, row.address),
        (ServerState::Ready, server.url.as_str().into())
    );
    assert!(has_label(&window, "Your library is up to date."));
    window.global::<Catalogue>().invoke_changed();
    settle();
    assert!(window.global::<Catalogue>().get_has_music());

    window.global::<Player>().invoke_play_song(0);
    settle();
    let start = Instant::now();
    while window
        .core()
        .now_playing()
        .is_none_or(|now| now.title != "Song 0")
    {
        assert!(start.elapsed() < Duration::from_secs(20), "nothing plays");
        std::thread::sleep(Duration::from_millis(5));
    }
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
    settle();
    let player = window.global::<Player>();
    assert_eq!(
        (player.get_title().as_str(), player.get_trouble()),
        ("Song 0", PlayTrouble::None)
    );

    window.global::<Sections>().set_current(Section::Servers);
    settle();
    click(&window, "Remove");
    assert_eq!(servers.get_servers().row_count(), 1, "it asks first");
    click(&window, "Remove server");
    assert_eq!(servers.get_servers().row_count(), 0);
    assert!(window.core().rove().sources().unwrap().is_empty());
}

#[test]
fn what_goes_wrong_is_said_and_the_form_is_kept() {
    let server = Server::start(&["joined/first.flac"]);
    server.refuse(true);
    let window = open();
    add(&window, &server.url);
    let servers = window.global::<Servers>();
    assert_eq!(servers.get_trouble(), ServerTrouble::Login);
    assert!(has_label(
        &window,
        "The server refused this user name or password."
    ));
    assert_eq!(servers.get_address(), server.url.as_str());
    assert_eq!(servers.get_servers().row_count(), 0);

    add(&window, "my server");
    assert_eq!(servers.get_trouble(), ServerTrouble::Address);

    // The same form works once the server lets Rove in.
    server.refuse(false);
    add(&window, &server.url);
    assert_eq!(servers.get_trouble(), ServerTrouble::None);
    assert_eq!(servers.get_servers().row_count(), 1);
}

/// The store of these tests forgets its logins at closing, as on a system without one.
#[test]
fn a_server_without_its_login_says_what_to_do_after_a_restart() {
    let server = Server::start(&["joined/first.flac"]);
    let window = open();
    add(&window, &server.url);
    let folder = Rc::clone(&window.folder);
    drop(window);

    let window = open_in(&folder);
    let servers = window.global::<Servers>();
    let row = servers.get_servers().row_data(0).unwrap();
    assert_eq!(
        (row.state, row.trouble),
        (ServerState::Failed, ServerTrouble::LoginLost)
    );
    add(&window, &server.url);
    assert_eq!(servers.get_servers().row_count(), 1);
    assert_eq!(
        servers.get_servers().row_data(0).unwrap().state,
        ServerState::Ready
    );
}
