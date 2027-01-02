//! Storing, matching, removing and listing what sources report.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Store, album, artist, id, key, on_album, track};
use rove_db::DbError;
use rove_db::repo::browse::{self, AlbumOrder, Page, TrackOrder};
use rove_db::repo::{catalogue, identity, sources};
use rove_types::{Album, ArtistCredit, ArtworkRef, CreditRole, ItemKind, Rating, Track};

const ALL: Page = Page {
    offset: 0,
    limit: 200,
};

fn identity_of(store: &Store, source: &str, remote: &str) -> i64 {
    let key = key(source, ItemKind::Track, remote);
    store
        .db
        .read(|conn| browse::track_by_key(conn, &key))
        .unwrap()
        .unwrap()
        .identity
}

/// Stores one track and returns its identity.
fn put(store: &Store, track: Track, match_key: &'static str) -> i64 {
    let key = track.key.clone();
    store.scan(&key.source, move |batch| {
        batch.track(&track, match_key).map(drop)
    });
    identity_of(store, key.source.as_str(), &key.remote_id)
}

fn with_mbid(track: Track, mbid: &str) -> Track {
    Track {
        recording_mbid: Some(mbid.to_owned()),
        ..track
    }
}

#[test]
fn a_track_comes_back_as_it_was_stored() {
    let store = Store::with(&["a"]);
    let cover = ArtworkRef {
        source: id("a"),
        remote_id: "al-1".into(),
    };
    let record = Album {
        artwork: Some(cover.clone()),
        year: Some(1999),
        ..album("a", "1", "LP")
    };
    let band = artist("a", "9", "Band");
    let credit = ArtistCredit {
        key: Some(band.key.clone()),
        name: band.name.clone(),
        role: CreditRole::Main,
    };
    let record = Album {
        credits: vec![credit.clone()],
        ..record
    };
    let song = Track {
        credits: vec![credit],
        rating: Rating::new(4),
        genres: ["Hip-Hop", "hip hop", " ", "Jazz"]
            .map(str::to_owned)
            .into(),
        moods: vec!["Calm".to_owned()],
        ..on_album(track("a", "x:/1", "Song", 200_000), &record, 3)
    };
    let expected = song.clone();
    store.scan(&id("a"), move |batch| {
        batch.artist(&band, "band")?;
        batch.album(&record, "lp band")?;
        batch.track(&song, "song band")?;
        batch.track(&song, "song band").map(drop)
    });

    let row = store
        .db
        .read(|conn| browse::track_by_key(conn, &expected.key))
        .unwrap()
        .unwrap();
    assert_eq!((&row.key, row.title.as_str()), (&expected.key, "Song"));
    assert_eq!(
        (row.disc, row.number, row.duration_ms),
        (1, Some(3), 200_000)
    );
    assert_eq!((row.rating, row.artwork), (Rating::new(4), Some(cover)));
    assert_eq!(row.album_title.as_deref(), Some("LP"));
    assert_eq!(store.number("SELECT count(*) FROM genre"), 2);
    assert_eq!(
        store.number("SELECT count(*) FROM track_mood WHERE mood = 'calm'"),
        1
    );
    assert_eq!(store.number("SELECT count(*) FROM track_artist"), 1);

    let artists = store.db.read(|conn| browse::artists(conn, ALL)).unwrap();
    let albums = store
        .db
        .read(|conn| browse::artist_albums(conn, artists.rows[0].id))
        .unwrap();
    assert_eq!(albums[0].title, "LP");
    let tracks = store
        .db
        .read(|conn| browse::album_tracks(conn, albums[0].id))
        .unwrap();
    assert_eq!(tracks.len(), 1);
}

#[test]
fn an_artist_has_their_own_albums_and_then_those_with_a_song_of_theirs() {
    let store = Store::with(&["a"]);
    let guest = artist("a", "9", "Guest");
    let credit = ArtistCredit {
        key: Some(guest.key.clone()),
        name: guest.name.clone(),
        role: CreditRole::Main,
    };
    let older = Album {
        year: Some(1980),
        ..album("a", "1", "Compilation")
    };
    let other = album("a", "2", "Unrelated");
    let own = Album {
        year: Some(1999),
        credits: vec![credit.clone()],
        ..album("a", "3", "Own")
    };
    let song = Track {
        credits: vec![credit],
        ..on_album(track("a", "x:/1", "Song", 200_000), &older, 1)
    };
    store.scan(&id("a"), move |batch| {
        batch.artist(&guest, "guest")?;
        batch.album(&older, "compilation")?;
        batch.album(&other, "unrelated")?;
        batch.album(&own, "own guest")?;
        batch.track(&song, "song guest").map(drop)
    });
    let artists = store.db.read(|conn| browse::artists(conn, ALL)).unwrap();
    let albums = store
        .db
        .read(|conn| browse::artist_albums(conn, artists.rows[0].id))
        .unwrap();
    let titles: Vec<_> = albums.iter().map(|album| album.title.as_str()).collect();
    assert_eq!(titles, ["Own", "Compilation"]);
}

#[test]
fn same_title_with_another_length_stays_apart() {
    let store = Store::with(&["a", "b", "c", "d"]);
    let studio = put(&store, track("a", "1", "Song", 200_000), "song band");
    assert_eq!(
        put(&store, track("b", "1", "Song", 201_500), "song band"),
        studio
    );
    assert_ne!(
        put(&store, track("b", "2", "Song", 320_000), "song band"),
        studio
    );
    // Compared with the first length, so a chain of small steps does not drift.
    assert_ne!(
        put(&store, track("c", "1", "Song", 203_000), "song band"),
        studio
    );
    assert_ne!(
        put(&store, track("c", "2", "Song", 200_000), "song other"),
        studio
    );
    let unknown = put(&store, track("d", "1", "Song", 0), "song band");
    assert_ne!(unknown, studio);
    assert_ne!(put(&store, track("d", "2", "Song", 200_000), ""), studio);
}

#[test]
fn the_musicbrainz_id_wins_over_title_and_length() {
    let store = Store::with(&["a", "b", "c"]);
    let first = put(
        &store,
        with_mbid(track("a", "1", "Song", 200_000), "ID-1"),
        "song",
    );
    let renamed = with_mbid(track("b", "1", "Lied", 260_000), "id-1");
    assert_eq!(put(&store, renamed, "lied"), first);
    let other = put(
        &store,
        with_mbid(track("b", "2", "Song", 200_000), "id-2"),
        "song",
    );
    assert_ne!(other, first);

    // An identity without an id takes over the first one it meets.
    let plain = put(&store, track("a", "2", "Tune", 100_000), "tune");
    assert_eq!(
        put(
            &store,
            with_mbid(track("b", "3", "Tune", 100_000), "id-3"),
            "tune"
        ),
        plain
    );
    assert_eq!(
        put(&store, with_mbid(track("c", "1", "X", 5_000), "id-3"), "x"),
        plain
    );
}

#[test]
fn an_item_keeps_its_identity_until_the_facts_contradict_it() {
    let store = Store::with(&["a", "b"]);
    let first = put(&store, track("a", "1", "Sogn", 200_000), "sogn");
    assert_eq!(put(&store, track("a", "1", "Song", 200_000), "song"), first);
    assert_eq!(
        put(&store, track("b", "1", "Song", 200_000), "song"),
        first,
        "follows the fix"
    );
    assert_ne!(
        put(&store, track("a", "1", "Song", 90_000), "song"),
        first,
        "another recording"
    );
    assert_eq!(identity_of(&store, "b", "1"), first);
}

#[test]
fn merged_identities_lead_to_their_target() {
    let store = Store::with(&["a", "b"]);
    let one = put(&store, track("a", "1", "One", 100_000), "one");
    let two = put(&store, track("a", "2", "Two", 100_000), "two");
    let merge = "UPDATE identity SET merged_into = ?1 WHERE id = ?2";
    store
        .db
        .write(move |tx| Ok(tx.execute(merge, [two, one])?))
        .unwrap();
    assert_eq!(put(&store, track("b", "1", "One", 100_000), "one"), two);
    assert_eq!(put(&store, track("a", "1", "One", 100_000), "one"), two);
    store
        .db
        .write(move |tx| Ok(tx.execute(merge, [one, two])?))
        .unwrap();
    let looped = store.db.read(|conn| identity::root(conn, one));
    assert!(matches!(looped, Err(DbError::NotFound(_))));
}

#[test]
fn a_full_scan_removes_what_it_did_not_see() {
    let store = Store::with(&["a", "b"]);
    for source in ["a", "b"] {
        store.scan(&id(source), move |batch| {
            batch.artist(&artist(source, "1", "Old"), "old")?;
            let record = album(source, "1", "Old LP");
            batch.album(&record, "old lp")?;
            batch.track(
                &on_album(track(source, "1", "Stays", 1000), &record, 1),
                "stays",
            )?;
            batch
                .track(
                    &on_album(track(source, "2", "Goes", 1000), &record, 2),
                    "goes",
                )
                .map(drop)
        });
    }
    store.scan(&id("a"), |batch| {
        batch.track(&track("a", "1", "Stays", 1000), "stays")?;
        assert_eq!(batch.remove_stale(ItemKind::Track)?, 1);
        assert_eq!(batch.remove_stale(ItemKind::Album)?, 1);
        assert_eq!(batch.remove_stale(ItemKind::Artist)?, 1);
        assert!(batch.remove_stale(ItemKind::Genre).is_err());
        assert!(
            batch
                .track(&track("b", "1", "Wrong source", 1), "")
                .is_err()
        );
        Ok(())
    });
    let count = |sql: &str| store.number(sql);
    assert_eq!(count("SELECT count(*) FROM track"), 3);
    assert_eq!(count("SELECT count(*) FROM album"), 1);
    assert_eq!(count("SELECT count(*) FROM search_ref"), 5);
    assert_eq!(count("SELECT count(*) FROM search"), 5);
    assert_eq!(
        count("SELECT count(*) FROM identity WHERE match_key = 'goes'"),
        1
    );

    store.scan(&id("b"), |batch| {
        assert!(batch.remove(&key("b", ItemKind::Track, "2"))?);
        assert!(!batch.remove(&key("b", ItemKind::Track, "2"))?);
        Ok(())
    });
    store.db.write(|tx| sources::remove(tx, &id("b"))).unwrap();
    assert_eq!(count("SELECT count(*) FROM track"), 1);
    assert_eq!(count("SELECT count(*) FROM search_ref"), 1);
    assert_eq!(count("SELECT count(*) FROM search"), 1);
}

#[test]
fn a_failed_batch_leaves_nothing() {
    let store = Store::with(&["a"]);
    let result = store.db.write(|tx| {
        catalogue::batch(tx, &id("a"), 1, |batch| -> Result<(), DbError> {
            batch.track(&track("a", "1", "Song", 1000), "song")?;
            Err(DbError::Invalid("on purpose"))
        })
    });
    assert!(result.is_err());
    assert_eq!(store.number("SELECT count(*) FROM track"), 0);
    assert_eq!(store.number("SELECT count(*) FROM search"), 0);
    assert_eq!(store.number("SELECT count(*) FROM identity"), 0);
}

#[test]
fn pages_cover_a_list_exactly_once() {
    let store = Store::with(&["a", "off"]);
    store.scan(&id("a"), |batch| {
        for n in 0..450_u32 {
            // Many equal titles and dates, so that only the row id separates them.
            let title = format!("Title {}", n % 7);
            let added_ms = (n % 5 != 0).then_some(i64::from(n % 3));
            let song = Track {
                added_ms,
                ..track("a", &n.to_string(), &title, 1000)
            };
            batch.track(&song, "")?;
            batch.album(
                &Album {
                    year: Some(2000),
                    ..album("a", &n.to_string(), &title)
                },
                "",
            )?;
        }
        Ok(())
    });
    store.scan(&id("off"), |batch| {
        batch.track(&track("off", "1", "A", 1), "").map(drop)
    });
    let mut off = common::source("off");
    off.enabled = false;
    store.db.write(move |tx| sources::update(tx, &off)).unwrap();

    let pages = |fetch: &dyn Fn(Page) -> (Vec<i64>, u32)| {
        let mut seen = Vec::new();
        for offset in (0..600).step_by(200) {
            // The limit is lowered to 200, so the steps still fit.
            let (ids, total) = fetch(Page {
                offset,
                limit: 100_000,
            });
            assert_eq!(total, 450);
            assert!(ids.len() <= 200);
            seen.extend(ids);
        }
        let mut unique = seen.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!((seen.len(), unique.len()), (450, 450));
    };
    for order in [TrackOrder::Title, TrackOrder::RecentlyAdded] {
        pages(&|page| {
            let list = store
                .db
                .read(|conn| browse::tracks(conn, order, page))
                .unwrap();
            (list.rows.iter().map(|row| row.id).collect(), list.total)
        });
    }
    for order in [
        AlbumOrder::Title,
        AlbumOrder::Artist,
        AlbumOrder::RecentlyAdded,
    ] {
        pages(&|page| {
            let list = store
                .db
                .read(|conn| browse::albums(conn, order, page))
                .unwrap();
            (list.rows.iter().map(|row| row.id).collect(), list.total)
        });
    }
}
