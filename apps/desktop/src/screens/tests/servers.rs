//! Adding, reading and removing a music server.

use std::time::Instant;

use super::subsonic::{Server, USER};
use super::*;
use crate::ui::{
    Catalogue, ChangeState, Finder, Lyrics, LyricsState, Picker, PickerState, PlayTrouble, Player,
    ServerState, ServerTrouble, Servers,
};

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

#[test]
fn a_song_becomes_a_favourite_and_stops_being_one() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    let window = open();
    add(&window, &server.url);
    let catalogue = window.global::<Catalogue>();
    let sections = window.global::<Sections>();
    catalogue.invoke_changed();
    settle();
    sections.set_current(Section::Favourites);
    settle();
    assert!(has_label(&window, "No favourites yet"));

    sections.set_current(Section::Songs);
    settle();
    let song = catalogue.get_rows().row_data(1).unwrap();
    assert!(!song.favourite);
    catalogue.invoke_set_favourite(song.key, true);
    settle();
    catalogue.invoke_changed();
    settle();
    assert!(catalogue.get_rows().row_data(1).unwrap().favourite);

    // The row in this list is the other song's in the whole list.
    sections.set_current(Section::Favourites);
    settle();
    assert_eq!(catalogue.get_rows().row_count(), 1);
    let player = window.global::<Player>();
    player.invoke_play_song(0);
    settle();
    let start = Instant::now();
    while window
        .core()
        .now_playing()
        .is_none_or(|now| now.title != "Song 1")
    {
        assert!(start.elapsed() < Duration::from_secs(20), "nothing plays");
        std::thread::sleep(Duration::from_millis(5));
    }
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
    settle();
    assert!(player.get_favourite());
    click(&window, "Favourite");
    catalogue.invoke_changed();
    settle();
    assert!(!player.get_favourite());
    assert!(has_label(&window, "No favourites yet"));
    let start = Instant::now();
    while !server.stars().is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the server keeps the star"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_search_plays_songs_and_opens_albums_and_artists() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    let window = open();
    add(&window, &server.url);
    window.global::<Catalogue>().invoke_changed();
    settle();
    window.global::<Sections>().set_current(Section::Search);
    settle();
    let finder = window.global::<Finder>();
    let look = |text: &str| {
        finder.set_text(text.into());
        finder.invoke_look();
        settle();
        let rows = finder.get_rows();
        rows.iter()
            .map(|row| row.title.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(look("night")[0], "Night Drive");
    assert_eq!(finder.get_rows().row_count(), 3, "the album and its songs");
    assert_eq!(look("song 1"), ["Song 1"]);
    assert!(look("nobody").is_empty());
    assert!(has_label(&window, "Nothing found for “nobody”."));

    look("night");
    finder.invoke_choose(2);
    settle();
    let title = finder.get_rows().row_data(2).unwrap().title;
    let start = Instant::now();
    while window
        .core()
        .now_playing()
        .is_none_or(|now| now.title != title.as_str())
    {
        assert!(start.elapsed() < Duration::from_secs(20), "nothing plays");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(look("").is_empty());

    assert_eq!(look("mara")[..2], ["Mara Voss", "Night Drive"]);
    assert!(has_label(&window, "Mara Voss, artist"));
    let catalogue = window.global::<Catalogue>();
    finder.invoke_choose(0);
    settle();
    assert!(has_label(&window, "Back to Artists"));
    assert_eq!(catalogue.get_inside_title(), "Mara Voss");
    assert!(has_label(&window, "1 album"));
    window.global::<Sections>().set_current(Section::Search);
    settle();
    finder.invoke_choose(1);
    settle();
    assert!(has_label(&window, "Back to Albums"));
    assert!(has_label(&window, "Mara Voss · 2 songs"));
    click(&window, "Back to Albums");
    assert_eq!(catalogue.get_depth(), 0);
}

#[test]
fn covers_come_from_the_server_once_their_rows_are_shown() {
    let server = Server::start(&["joined/first.flac"]);
    let window = open();
    add(&window, &server.url);
    let catalogue = window.global::<Catalogue>();
    catalogue.invoke_changed();
    window.global::<Sections>().set_current(Section::Songs);
    settle();
    let start = Instant::now();
    loop {
        let cover = catalogue.get_rows().row_data(0).unwrap().cover;
        settle();
        if let Some(pixels) = cover.to_rgba8() {
            assert_eq!(pixels.as_slice()[0], slint::Rgba8Pixel::new(0, 0, 255, 255));
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no cover");
    }
}

#[test]
fn a_playlist_opens_plays_and_closes() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    server.add_playlist("Night", &[1, 0, 1]);
    server.add_playlist("Zero", &[]);
    let window = open();
    add(&window, &server.url);
    let catalogue = window.global::<Catalogue>();
    catalogue.invoke_changed();
    window.global::<Sections>().set_current(Section::Playlists);
    settle();
    assert!(has_label(&window, "2 playlists"));
    // The rows are read once they are shown.
    settle();
    let titles = || {
        let rows = catalogue.get_rows();
        let _ = rows.iter().count();
        settle();
        rows.iter()
            .map(|row| row.title.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(), ["Night", "Zero"]);
    click(&window, "Night, 3 songs");
    assert!(has_label(&window, "Back to Playlists"));
    assert_eq!(catalogue.get_inside_title(), "Night");
    assert_eq!(titles(), ["Song 1", "Song 0", "Song 1"]);

    catalogue.invoke_play_inside(1);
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

    click(&window, "Back to Playlists");
    assert_eq!(titles(), ["Night", "Zero"]);
    click(&window, "Zero, 0 songs");
    assert!(has_label(&window, "0 songs"));
    // Choosing the section that is open also leads back.
    click(&window, "Playlists");
    assert!(!catalogue.get_inside());
}

#[test]
fn play_counts_can_be_left_alone() {
    let window = open();
    let player = window.global::<Player>();
    assert!(player.get_report_plays());
    window
        .window()
        .set_size(slint::LogicalSize::new(1000.0, 2000.0));
    window.global::<Sections>().set_current(Section::Settings);
    settle();
    click(&window, "Leave alone");
    assert!(!player.get_report_plays());
    let folder = Rc::clone(&window.folder);
    drop(window);
    let window = open_in(&folder);
    assert!(!window.global::<Player>().get_report_plays());
}

#[test]
fn an_artist_opens_then_an_album_and_back() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    let window = open();
    add(&window, &server.url);
    let catalogue = window.global::<Catalogue>();
    catalogue.invoke_changed();
    window.global::<Sections>().set_current(Section::Artists);
    settle();
    settle();
    click(&window, "Mara Voss");
    settle();
    assert!(has_label(&window, "Back to Artists"));
    assert!(has_label(&window, "1 album"));
    click(&window, "Night Drive, Mara Voss");
    settle();
    assert!(has_label(&window, "Back to Mara Voss"));
    assert!(has_label(&window, "Mara Voss · 2 songs"));
    click(&window, "Play");
    let start = Instant::now();
    while window
        .core()
        .now_playing()
        .is_none_or(|now| now.title != "Song 0")
    {
        assert!(start.elapsed() < Duration::from_secs(20), "nothing plays");
        std::thread::sleep(Duration::from_millis(5));
    }
    click(&window, "Back to Mara Voss");
    assert!(has_label(&window, "1 album"));
    click(&window, "Back to Artists");
    assert_eq!(catalogue.get_depth(), 0);
    assert!(has_label(&window, "1 artist"));
}

#[test]
fn lyrics_follow_the_song_and_go_to_a_line() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    let window = open();
    add(&window, &server.url);
    let catalogue = window.global::<Catalogue>();
    catalogue.invoke_changed();
    window.global::<Sections>().set_current(Section::Songs);
    settle();
    let player = window.global::<Player>();
    player.invoke_play_song(0);
    let tick = || {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(250));
        settle();
    };
    let wait_for = |title: &str| {
        let start = Instant::now();
        loop {
            tick();
            if player.get_title() == title {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "nothing plays");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    wait_for("Song 0");
    player.invoke_toggle();
    click(&window, "Lyrics");
    (0..3).for_each(|_| tick());
    let lyrics = window.global::<Lyrics>();
    // The version with times is the better one.
    assert_eq!(
        (lyrics.get_state(), lyrics.get_timed()),
        (LyricsState::Ready, true)
    );
    assert_eq!(lyrics.get_current(), 0);
    assert!(has_label(&window, "Last line"));
    click(&window, "First line");

    player.invoke_next();
    wait_for("Song 1");
    tick();
    assert_eq!(lyrics.get_state(), LyricsState::Missing);
    assert!(has_label(&window, "There are no lyrics for this song."));
    click(&window, "Close lyrics");
    assert!(!lyrics.get_open());

    // The Escape key closes it with and without lines, also after the lines went away.
    click(&window, "Lyrics");
    press(&window, Key::Escape);
    assert!(!lyrics.get_open());
    player.invoke_previous();
    wait_for("Song 0");
    click(&window, "Lyrics");
    (0..3).for_each(|_| tick());
    assert_eq!(lyrics.get_state(), LyricsState::Ready);
    press(&window, Key::Escape);
    assert!(!lyrics.get_open());
    click(&window, "Lyrics");
    player.invoke_next();
    wait_for("Song 1");
    tick();
    press(&window, Key::Escape);
    assert!(!lyrics.get_open());
}

#[test]
fn a_song_goes_into_a_playlist_and_into_a_new_one() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    server.add_playlist("Morning", &[0]);
    server.add_playlist("Night", &[0]);
    let window = open();
    add(&window, &server.url);
    let catalogue = window.global::<Catalogue>();
    let sections = window.global::<Sections>();
    catalogue.invoke_changed();
    sections.set_current(Section::Songs);
    settle();
    let song = catalogue.get_rows().row_data(1).unwrap();
    let picker = window.global::<Picker>();
    let count = |row: usize| picker.get_rows().row_data(row).unwrap().songs;

    picker.invoke_pick(song.key.clone(), song.title.clone());
    settle();
    assert!(has_label(&window, "2 playlists you can change"));
    picker.set_text("nIg".into());
    picker.invoke_look();
    settle();
    click(&window, "Night, 1 song");
    settle();
    assert!(!picker.get_open());
    assert!(has_label(&window, "Added to Night."));

    picker.invoke_pick(song.key.clone(), song.title.clone());
    settle();
    assert_eq!((count(0), count(1)), (1, 2));
    picker.set_text("Rain".into());
    picker.invoke_look();
    settle();
    click(&window, "Public, everyone on the server");
    click(&window, "Make a new playlist");
    assert!(server.is_public(2));
    settle();
    assert!(has_label(&window, "Added to Rain."));

    // What did not work is said, and can be tried again.
    picker.invoke_pick(song.key, song.title);
    settle();
    assert_eq!(picker.get_rows().row_count(), 3);
    server.take_down(true);
    picker.invoke_choose(0);
    settle();
    assert_eq!(picker.get_state(), PickerState::Failed);
    server.take_down(false);
    picker.invoke_choose(0);
    settle();
    assert!(has_label(&window, "Added to Morning."));

    // A song of a folder has no playlists to go to.
    picker.invoke_pick("folder x".into(), "X".into());
    settle();
    assert_eq!(picker.get_state(), PickerState::Impossible);
    click(&window, "Cancel");
    assert!(!picker.get_open());
}

#[test]
fn a_playlist_loses_a_song_gets_a_name_and_is_deleted() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    server.add_playlist("Night", &[1, 0, 1]);
    let window = open();
    add(&window, &server.url);
    let catalogue = window.global::<Catalogue>();
    catalogue.invoke_changed();
    window.global::<Sections>().set_current(Section::Playlists);
    settle();
    settle();
    assert!(!catalogue.get_can_change());
    click(&window, "Night, 3 songs");
    settle();
    assert!(catalogue.get_can_change());
    catalogue.invoke_take_out(0);
    settle();
    catalogue.invoke_changed();
    settle();
    let titles = || {
        let rows = catalogue.get_rows();
        rows.iter()
            .map(|row| row.title.to_string())
            .collect::<Vec<_>>()
    };
    let _ = titles();
    settle();
    assert_eq!(titles(), ["Song 0", "Song 1"]);

    click(&window, "Rename");
    catalogue.invoke_rename(" Day ".into());
    settle();
    assert_eq!(catalogue.get_inside_title(), "Day");
    assert!(has_label(&window, "Rename"), "it no longer asks");

    click(&window, "Make public");
    settle();
    assert!(server.is_public(0) && has_label(&window, "Make private"));

    click(&window, "Delete");
    assert_eq!(catalogue.get_depth(), 1, "it asks first");
    server.take_down(true);
    click(&window, "Delete playlist");
    assert_eq!(catalogue.get_change(), ChangeState::Failed);
    assert_eq!(catalogue.get_depth(), 1);
    server.take_down(false);
    click(&window, "Delete playlist");
    catalogue.invoke_changed();
    settle();
    assert_eq!(catalogue.get_depth(), 0);
    assert!(has_label(&window, "No playlists yet"));
}

#[test]
fn an_album_is_downloaded_and_removed_again() {
    let server = Server::start(&["joined/first.flac", "joined/second.flac"]);
    let window = open();
    add(&window, &server.url);
    let catalogue = window.global::<Catalogue>();
    catalogue.invoke_changed();
    window.global::<Sections>().set_current(Section::Albums);
    settle();
    settle();
    assert!(!has_label(&window, "Download"));
    catalogue.invoke_open(0);
    settle();
    settle();
    click(&window, "Download");
    let start = Instant::now();
    while catalogue.get_downloads().done < 2 {
        assert!(start.elapsed() < Duration::from_secs(20), "no download");
        catalogue.invoke_changed();
        settle();
    }
    // The rows may have been read just before the last song was stored. The program is told of that song as well.
    catalogue.invoke_changed();
    settle();
    let _ = catalogue.get_rows().iter().count();
    settle();
    assert!(has_label(&window, "Downloaded. Plays without the server."));
    assert!(!has_label(&window, "Download"), "all of it is there");
    let rows = catalogue.get_rows();
    assert!(rows.iter().all(|row| row.downloaded));

    click(&window, "Remove download");
    settle();
    assert_eq!(catalogue.get_downloads().done, 0);
    assert!(has_label(&window, "Download"));
}
