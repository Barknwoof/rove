//! Search over the stored library, with friendly and hostile text.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Store, album, artist, id, on_album, track};
use rove_db::repo::sources;
use rove_db::search::{Limits, Results, search};
use rove_types::{Album, Track};

const LIMITS: Limits = Limits {
    tracks: 50,
    albums: 50,
    artists: 50,
};

fn library() -> Store {
    let store = Store::with(&["a"]);
    store.scan(&id("a"), |batch| {
        batch.artist(&artist("a", "1", "Björk"), "bjork")?;
        let record = Album {
            artist_text: "Björk".to_owned(),
            ..album("a", "1", "Homogenic")
        };
        batch.album(&record, "homogenic bjork")?;
        let titles = [
            "Jóga",
            "Hunter",
            "NEAR(love, 2) AND \"war\" OR title:x*",
            "E\u{301}toile",
            "東京 Night",
            "AC/DC tribute",
        ];
        for (number, title) in (1..).zip(titles) {
            let song = track("a", &number.to_string(), title, 1000);
            let song = Track {
                artist_text: "Björk".to_owned(),
                ..song
            };
            batch.track(&on_album(song, &record, number), "")?;
        }
        Ok(())
    });
    store
}

fn find(store: &Store, text: &str) -> Results {
    store.db.read(|conn| search(conn, text, LIMITS)).unwrap()
}

fn titles(store: &Store, text: &str) -> Vec<String> {
    find(store, text)
        .tracks
        .into_iter()
        .map(|track| track.title)
        .collect()
}

#[test]
fn words_match_by_prefix_without_case_or_accents() {
    let store = library();
    assert_eq!(titles(&store, "joga"), ["Jóga"]);
    assert_eq!(titles(&store, "JÓ"), ["Jóga"]);
    assert_eq!(titles(&store, "hunt bjo"), ["Hunter"]);
    assert_eq!(titles(&store, "etoile"), ["E\u{301}toile"]);
    assert_eq!(titles(&store, "e\u{301}toi"), ["E\u{301}toile"]);
    assert_eq!(titles(&store, "\u{e9}toile"), ["E\u{301}toile"]);
    assert_eq!(titles(&store, "東"), ["東京 Night"]);
    assert_eq!(titles(&store, "ac/dc"), ["AC/DC tribute"]);
    assert!(titles(&store, "hunter missing").is_empty());
    assert_eq!(
        titles(&store, "homogenic").len(),
        6,
        "tracks are found by album title"
    );

    let found = find(&store, "bjork");
    assert_eq!(
        (found.tracks.len(), found.albums.len(), found.artists.len()),
        (6, 1, 1)
    );
}

#[test]
fn a_title_match_comes_before_an_album_match() {
    let store = library();
    store.scan(&id("a"), |batch| {
        batch
            .track(&track("a", "99", "Homogenic", 1000), "")
            .map(drop)
    });
    assert_eq!(titles(&store, "homogenic")[0], "Homogenic");
}

#[test]
fn no_text_can_break_the_query() {
    let store = library();
    for text in [
        "", " ", "\t\n", "*", "\"", "\"\"\"", "***", "()", "-", "'", ";", "\0", "\u{301}",
    ] {
        assert_eq!(find(&store, text), Results::default(), "{text:?}");
    }
    let hostile = "NEAR(love, 2) AND \"war\" OR title:x*";
    assert_eq!(titles(&store, hostile), [hostile]);
    assert_eq!(titles(&store, "NEAR("), [hostile]);
    assert_eq!(titles(&store, "NEAR(love"), [hostile]);
    assert_eq!(titles(&store, "\"war"), [hostile]);
    for text in [
        "title:hunter",
        "hunter OR joga",
        "NOT hunter",
        "^hunter",
        "{title artist}:x",
        "'; DROP TABLE track; --",
        "a\0b\" OR \"1",
        "Ⓐ",
        "ⅷ ½ ²",
        "🎵 a",
        "\"* \"* a\"*",
        &"long ".repeat(5_000),
        &"x".repeat(100_000),
    ] {
        find(&store, text);
    }
    // These words are not operators, so both must be present.
    assert!(titles(&store, "hunter OR joga").is_empty());
    assert_eq!(titles(&store, "hunter*"), ["Hunter"]);
    assert_eq!(store.number("SELECT count(*) FROM track"), 6);
}

#[test]
fn the_index_follows_changes() {
    let store = library();
    store.scan(&id("a"), |batch| {
        batch.album(&album("a", "1", "Vespertine"), "")?;
        batch.artist(&artist("a", "1", "Someone"), "")?;
        batch.track(&track("a", "2", "Cocoon", 1000), "").map(drop)
    });
    assert!(titles(&store, "hunter").is_empty());
    assert_eq!(titles(&store, "cocoon"), ["Cocoon"]);
    assert!(titles(&store, "homogenic").is_empty());
    assert_eq!(titles(&store, "vespertine").len(), 5);
    assert!(find(&store, "bjork").artists.is_empty());
    assert_eq!(find(&store, "someone").artists.len(), 1);

    store.scan(&id("a"), |batch| {
        batch.remove(&album("a", "1", "").key).map(drop)
    });
    assert!(titles(&store, "vespertine").is_empty());
    assert_eq!(titles(&store, "joga"), ["Jóga"]);

    let mut hidden = common::source("a");
    hidden.enabled = false;
    store
        .db
        .write(move |tx| sources::update(tx, &hidden))
        .unwrap();
    assert!(titles(&store, "cocoon").is_empty());
}

#[test]
fn limits_apply_to_each_kind() {
    let store = library();
    let limits = Limits {
        tracks: 2,
        albums: 0,
        artists: 1,
    };
    let found = store.db.read(|conn| search(conn, "bjork", limits)).unwrap();
    assert_eq!(
        (found.tracks.len(), found.albums.len(), found.artists.len()),
        (2, 0, 1)
    );
}
