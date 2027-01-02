//! Lists and empty states with a real library.

use rove_app::NewSource;
use rove_types::{Album, AlbumRef, Artist, Item, ItemKey, ItemKind, SourceId, Track};

use super::*;
use crate::ui::{Catalogue, RowData};

fn add_source(core: &Core) -> SourceId {
    let source = NewSource {
        kind: "test".to_owned(),
        name: "Test".to_owned(),
        config_json: "{}".to_owned(),
        credential: None,
    };
    core.rove().add_source(source).unwrap()
}

/// Tracks `from..to`, all on one album of one artist.
fn add_tracks(core: &Core, source: &SourceId, from: u32, to: u32) {
    let key = |kind, id: String| ItemKey::new(source.clone(), kind, id);
    let album_key = key(ItemKind::Album, "album".to_owned());
    let mut album = Album::new(album_key.clone(), "Album 1", "Artist 1");
    album.year = Some(1999);
    let mut items = vec![
        Item::Artist(Box::new(Artist::new(
            key(ItemKind::Artist, "artist".to_owned()),
            "Artist 1",
        ))),
        Item::Album(Box::new(album)),
    ];
    for number in from..to {
        let id = key(ItemKind::Track, number.to_string());
        let mut track = Track::new(id, format!("Track {number:05}"), "Artist 1");
        track.duration_ms = 61_000;
        track.album = Some(AlbumRef {
            key: album_key.clone(),
            title: "Album 1".to_owned(),
        });
        items.push(Item::Track(Box::new(track)));
    }
    core.rove().store_items(source, items).unwrap();
}

fn go(window: &MainWindow, section: Section) {
    window.global::<Sections>().set_current(section);
    settle();
}

fn rows(window: &MainWindow) -> Vec<ElementHandle> {
    let mut rows = with_role(window, AccessibleRole::ListItem);
    // The sidebar comes first.
    rows.drain(..15);
    rows
}

/// What the core announces, which has no event loop to arrive on in a test.
fn library_changed(window: &MainWindow) {
    window.global::<Catalogue>().invoke_changed();
    settle();
}

fn selected(window: &MainWindow) -> SharedString {
    let rows = rows(window);
    let mut rows = rows
        .iter()
        .filter(|row| row.accessible_item_selected() == Some(true));
    let row = rows.next().expect("the current row is visible");
    assert!(rows.next().is_none());
    row.accessible_label().unwrap()
}

#[test]
fn empty_states_follow_the_library() {
    let window = open();
    assert!(has_label(&window, "No music yet"));
    go(&window, Section::Songs);
    assert!(has_label(&window, "No songs yet"));

    let core = window.core();
    let source = add_source(&core);
    library_changed(&window);
    let texts = labels(&with_role(&window, AccessibleRole::Text));
    assert!(
        texts
            .iter()
            .any(|text| text.contains("have not brought any yet"))
    );

    add_tracks(&core, &source, 0, 3);
    library_changed(&window);
    assert!(has_label(&window, "3 songs"));
    assert_eq!(rows(&window).len(), 3);
    go(&window, Section::Genres);
    assert!(has_label(&window, "Not ready yet"));

    go(&window, Section::Songs);
    core.rove().remove_source(&source).unwrap();
    library_changed(&window);
    assert!(has_label(&window, "No songs yet"));
}

#[test]
fn songs_albums_and_artists_show_their_rows() {
    let window = open();
    let core = window.core();
    add_tracks(&core, &add_source(&core), 0, 2);
    go(&window, Section::Songs);
    let songs = rows(&window);
    assert_eq!(
        labels(&songs),
        [
            "Track 00000, Artist 1, Album 1, 1:01",
            "Track 00001, Artist 1, Album 1, 1:01"
        ]
    );
    assert_eq!(songs[1].accessible_item_index(), Some(1));
    assert_eq!(songs[1].accessible_item_count(), Some(2));
    go(&window, Section::Albums);
    assert_eq!(labels(&rows(&window)), ["Album 1, Artist 1, 1999"]);
    assert!(has_label(&window, "1 album"));
    go(&window, Section::Artists);
    assert_eq!(labels(&rows(&window)), ["Artist 1"]);
}

#[test]
fn the_keyboard_moves_through_a_long_list() {
    let window = open();
    let core = window.core();
    add_tracks(&core, &add_source(&core), 0, 1000);
    go(&window, Section::Songs);
    assert!(rows(&window).len() < 40, "only the visible rows exist");

    press(&window, Key::Tab);
    let is_selected = |row: &ElementHandle| row.accessible_item_selected() == Some(true);
    assert!(
        !rows(&window).iter().any(is_selected),
        "nothing is chosen yet"
    );
    press(&window, Key::Tab);
    assert_eq!(selected(&window), "Track 00000, Artist 1, Album 1, 1:01");
    press(&window, Key::DownArrow);
    assert_eq!(selected(&window), "Track 00001, Artist 1, Album 1, 1:01");
    press(&window, Key::End);
    assert_eq!(selected(&window), "Track 00999, Artist 1, Album 1, 1:01");
    press(&window, Key::DownArrow);
    assert_eq!(selected(&window), "Track 00999, Artist 1, Album 1, 1:01");
    press(&window, Key::PageUp);
    press(&window, Key::UpArrow);
    assert!(selected(&window).as_str() < "Track 00995");
    press(&window, Key::Home);
    press(&window, Key::UpArrow);
    assert_eq!(selected(&window), "Track 00000, Artist 1, Album 1, 1:01");
}

#[test]
fn a_list_follows_changes_and_keeps_its_place() {
    let window = open();
    let core = window.core();
    let source = add_source(&core);
    add_tracks(&core, &source, 100, 500);
    go(&window, Section::Songs);
    press(&window, Key::Tab);
    press(&window, Key::Tab);
    press(&window, Key::End);
    assert_eq!(selected(&window), "Track 00499, Artist 1, Album 1, 1:01");

    // The pages in memory are now of an old version. They answer `Stale` first.
    add_tracks(&core, &source, 0, 50);
    library_changed(&window);
    assert!(has_label(&window, "450 songs"));
    let model = window.global::<Catalogue>().get_rows();
    let title = |row: RowData| row.title;
    assert_eq!(model.row_data(0).map(title).unwrap(), "Track 00100");
    settle();
    assert_eq!(model.row_data(0).map(title).unwrap(), "Track 00000");
    assert_eq!(model.row_data(399).map(title).unwrap(), "Track 00449");
}

#[test]
fn a_list_that_cannot_be_read_says_so() {
    let window = open();
    let core = window.core();
    add_tracks(&core, &add_source(&core), 0, 3);
    core.close();
    go(&window, Section::Songs);
    assert!(has_label(&window, "This list could not be read"));
}

#[test]
fn a_mix_is_named_opens_and_cannot_be_changed() {
    let window = open();
    let core = &window.core();
    let source = add_source(core);
    add_tracks(core, &source, 0, 40);
    core.rove().refresh_mixes().unwrap();
    library_changed(&window);
    go(&window, Section::Discovery);
    assert!(has_label(&window, "1 playlist"));
    let catalogue = window.global::<Catalogue>();
    let titles = || {
        let _ = catalogue.get_rows().iter().count();
        settle();
        let rows = catalogue.get_rows();
        rows.iter().map(|row| row.title).collect::<Vec<_>>()
    };
    assert_eq!(titles(), ["The 1990s"]);
    let labels: Vec<_> = rows(&window)
        .iter()
        .map(ElementHandle::accessible_label)
        .collect();
    assert_eq!(labels, [Some("The 1990s, 40 songs".into())]);
    catalogue.invoke_open(0);
    settle();
    assert_eq!(catalogue.get_inside_title(), "The 1990s");
    assert_eq!(catalogue.get_inside_detail(), "Other songs every day");
    assert!(has_label(&window, "Back to Discovery"));
    assert_eq!(titles().len(), 40);
    assert!(!catalogue.get_can_change());
    catalogue.invoke_back(Section::Discovery);
    settle();
    assert_eq!(titles(), ["The 1990s"]);
}
