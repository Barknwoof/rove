//! Mixes from a library and a history in a real database.

#![allow(clippy::unwrap_used)]

use std::collections::{HashMap, HashSet};

use rove_db::Database;
use rove_db::repo::browse::TrackRow;
use rove_db::repo::sources::{self, Source};
use rove_db::repo::{browse, catalogue, marks, playlists, stats};
use rove_intel::mixes::{self, MixKind, MixRow, Reason};
use rove_intel::recorder::{self, Ended, Listen};
use rove_types::{
    Album, AlbumRef, Artist, ArtistCredit, CreditRole, ItemKey, ItemKind, SourceId, Track,
};
use tempfile::TempDir;

const DAY: i64 = 24 * 60 * 60_000;
/// Noon in most of the world, in 2027.
const NOW: i64 = 20_820 * DAY + DAY / 2;
const LENGTH: u64 = 200_000;
const ARTISTS: i64 = 12;
const ALBUMS: i64 = 2;
const TRACKS: i64 = 8;
const GENRES: [&str; 3] = ["Rock", "Jazz", "Folk"];

fn key(source: &str, kind: ItemKind, id: &str) -> ItemKey {
    ItemKey::new(SourceId::new(source).unwrap(), kind, id)
}

struct Store {
    _folder: TempDir,
    db: Database,
}

impl Store {
    fn empty() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let db = Database::open(&folder.path().join("rove.db")).unwrap();
        Self {
            _folder: folder,
            db,
        }
    }

    /// 12 artists with two albums of eight songs. Artist `n` plays genre `n % 3`, in the 1970s to 1990s, and every
    /// album was added long ago.
    fn full() -> Self {
        let store = Self::empty();
        store.add("home");
        store
    }

    fn add(&self, name: &'static str) {
        let source = Source {
            id: SourceId::new(name).unwrap(),
            kind: "test".to_owned(),
            name: name.to_owned(),
            config_json: "{}".to_owned(),
            credential_ref: None,
            enabled: true,
        };
        self.db
            .write(move |tx| {
                sources::add(tx, &source)?;
                catalogue::batch(tx, &source.id, 1, |batch| {
                    for a in 0..ARTISTS {
                        let artist = key(name, ItemKind::Artist, &a.to_string());
                        batch.artist(&Artist::new(artist.clone(), format!("Artist {a}")), "")?;
                        for b in 0..ALBUMS {
                            let title = format!("Album {a}-{b}");
                            let album = key(name, ItemKind::Album, &format!("{a}-{b}"));
                            let new = Album::new(album.clone(), &title, format!("Artist {a}"));
                            batch.album(&new, "")?;
                            for t in 0..TRACKS {
                                let id = format!("{a}-{b}-{t}");
                                let new = Track {
                                    credits: vec![ArtistCredit {
                                        key: Some(artist.clone()),
                                        name: format!("Artist {a}"),
                                        role: CreditRole::Main,
                                    }],
                                    album: Some(AlbumRef {
                                        key: album.clone(),
                                        title: title.clone(),
                                    }),
                                    number: Some(u32::try_from(t).unwrap() + 1),
                                    duration_ms: LENGTH,
                                    year: Some(1970 + i32::try_from(a % 3).unwrap() * 10),
                                    genres: vec![GENRES[usize::try_from(a % 3).unwrap()].into()],
                                    added_ms: Some(NOW - 400 * DAY),
                                    ..Track::new(
                                        key(name, ItemKind::Track, &id),
                                        format!("Song {id}"),
                                        format!("Artist {a}"),
                                    )
                                };
                                batch.track(&new, "")?;
                            }
                        }
                    }
                    Ok(())
                })
            })
            .unwrap();
    }

    fn song(&self, id: &str) -> TrackRow {
        let key = key("home", ItemKind::Track, id);
        self.db
            .read(|conn| browse::track_by_key(conn, &key))
            .unwrap()
            .unwrap()
    }

    fn play(&self, id: &str, started_ms: i64, heard_ms: u64) {
        let row = self.song(id);
        let listen = Listen {
            track_identity: row.identity,
            album_identity: row.album_identity,
            title: row.title,
            artist: row.artist_text,
            album: row.album_title,
            key: Some(row.key),
            started_ms,
            heard_ms,
            duration_ms: LENGTH,
            ended: Ended::MovedOn,
            context: None,
        };
        assert!(
            self.db
                .write(move |tx| recorder::record(tx, listen))
                .unwrap()
        );
    }

    fn star(&self, kind: ItemKind, id: &str, since: i64) {
        let key = key("home", kind, id);
        assert!(
            self.db
                .write(move |tx| marks::set_starred(tx, &key, Some(since)))
                .unwrap()
        );
    }

    /// Returns false if the stored mixes were still right.
    fn refresh(&self, now: i64) -> bool {
        let Some(fresh) = self.db.read(|conn| mixes::prepare(conn, now)).unwrap() else {
            return false;
        };
        self.db
            .write(move |tx| mixes::store(tx, &fresh, now))
            .unwrap();
        true
    }

    fn list(&self) -> Vec<MixRow> {
        self.db.read(mixes::list).unwrap()
    }

    fn kinds(&self) -> Vec<MixKind> {
        self.list().into_iter().map(|mix| mix.kind).collect()
    }

    /// The songs of a mix with the reason for each.
    fn mix(&self, kind: MixKind) -> Vec<(TrackRow, Reason)> {
        let mixes = self.list();
        let found = mixes.iter().find(|mix| mix.kind == kind);
        let id = found.unwrap_or_else(|| panic!("no {kind:?}")).id;
        self.songs(id)
    }

    fn songs(&self, id: i64) -> Vec<(TrackRow, Reason)> {
        let tracks = self
            .db
            .read(|conn| playlists::all_tracks(conn, id))
            .unwrap();
        let reasons = self.db.read(|conn| mixes::reasons(conn, id)).unwrap();
        assert_eq!(tracks.len(), reasons.len());
        let reasons = reasons.into_iter().map(Option::unwrap);
        tracks.into_iter().zip(reasons).collect()
    }
}

fn names(songs: &[(TrackRow, Reason)]) -> Vec<&str> {
    songs.iter().map(|(row, _)| &*row.key.remote_id).collect()
}

#[test]
fn an_empty_library_has_no_mixes() {
    let store = Store::empty();
    assert!(store.refresh(NOW));
    assert_eq!(store.kinds(), []);
}

#[test]
fn without_a_history_nothing_claims_to_know_the_listener() {
    let store = Store::full();
    store.refresh(NOW);
    let kinds = store.kinds();
    for kind in [
        MixKind::ForYou,
        MixKind::OnRepeat,
        MixKind::Discovery,
        MixKind::MostPlayed,
        MixKind::RecentlyAdded,
        MixKind::ForgottenFavourites,
        MixKind::UnfinishedAlbums,
    ] {
        assert!(!kinds.contains(&kind), "{kind:?}");
    }
    assert_eq!(kinds[0], MixKind::RandomAlbums);
    let count = |matches: fn(&MixKind) -> bool| kinds.iter().filter(|kind| matches(kind)).count();
    assert_eq!(count(|kind| matches!(kind, MixKind::Artist(_))), 6);
    assert_eq!(count(|kind| matches!(kind, MixKind::Genre(_))), 3);
    let decades = [1990, 1980, 1970].map(MixKind::Decade);
    assert_eq!(kinds[kinds.len() - 3..], decades);
}

#[test]
fn every_mix_is_full_varied_and_without_repeats() {
    let store = Store::full();
    store.star(ItemKind::Artist, "4", NOW - DAY);
    store.refresh(NOW);
    for mix in store.list() {
        let songs = store.songs(mix.id);
        assert_eq!(songs.len(), mix.track_count as usize);
        assert!((25..=50).contains(&songs.len()), "{:?}", mix.kind);
        let different: HashSet<i64> = songs.iter().map(|(row, _)| row.identity).collect();
        assert_eq!(different.len(), songs.len(), "{:?}", mix.kind);
        if mix.kind != MixKind::RandomAlbums {
            let apart = |two: &[(TrackRow, Reason)]| two[0].0.artist_text != two[1].0.artist_text;
            assert!(songs.windows(2).all(apart), "{:?}", mix.kind);
        }
        match mix.kind {
            MixKind::Genre(_) => {
                let genre = GENRES
                    .iter()
                    .position(|genre| *genre == mix.subject)
                    .unwrap();
                for (row, reason) in &songs {
                    assert_eq!(*reason, Reason::SharesGenre(mix.subject.clone()));
                    let artist: usize = row.artist_text["Artist ".len()..].parse().unwrap();
                    assert_eq!(artist % 3, genre);
                }
            }
            MixKind::Artist(_) => {
                assert_eq!(songs[0].0.artist_text, mix.subject);
                let own = songs
                    .iter()
                    .filter(|(row, _)| row.artist_text == mix.subject);
                assert_eq!(own.count(), 15);
            }
            _ => {}
        }
    }
}

#[test]
fn mixes_stay_all_day_and_change_the_next() {
    let store = Store::full();
    store.star(ItemKind::Artist, "1", NOW - DAY);
    assert!(store.refresh(NOW));
    let before = store.list();
    let songs: Vec<_> = before.iter().map(|mix| store.songs(mix.id)).collect();
    assert!(!store.refresh(NOW + 60_000), "nothing changed");

    // A play moves at most the songs that depend on it.
    store.play("7-0-0", NOW, LENGTH);
    assert!(store.refresh(NOW + 60_000));
    let decade = MixKind::Decade(1970);
    let old = before.iter().position(|mix| mix.kind == decade).unwrap();
    assert_eq!(names(&store.mix(decade)), names(&songs[old]));

    assert!(store.refresh(NOW + DAY));
    assert_ne!(names(&store.mix(decade)), names(&songs[old]));
    let id = |list: &[MixRow]| list.iter().find(|mix| mix.kind == decade).unwrap().id;
    assert_eq!(id(&store.list()), id(&before), "an open mix stays open");
}

#[test]
fn most_played_and_on_repeat_count_plays_to_the_end() {
    let store = Store::full();
    for song in 0..12 {
        let id = format!("{song}-0-0");
        // Song 0 three times, the others twice, and one more play that was not finished.
        for play in 0..if song == 0 { 3 } else { 2 } {
            store.play(&id, NOW - (40 + song + play) * DAY, LENGTH);
        }
        store.play(&id, NOW - 39 * DAY, 100_000);
    }
    store.play("5-1-1", NOW - DAY, LENGTH);
    store.refresh(NOW);
    let most = store.mix(MixKind::MostPlayed);
    assert_eq!(most.len(), 12, "one play is not often");
    assert_eq!(most[0].0.key.remote_id.as_ref(), "0-0-0");
    assert_eq!(most[0].1, Reason::Played { times: 3 });
    assert_eq!(most[1].1, Reason::Played { times: 2 });
    assert!(!store.kinds().contains(&MixKind::OnRepeat));

    for song in 0..12 {
        for play in 1..=2 {
            store.play(&format!("{song}-1-0"), NOW - play * DAY, LENGTH);
        }
    }
    store.refresh(NOW);
    let repeat = store.mix(MixKind::OnRepeat);
    assert_eq!(repeat.len(), 12);
    assert!(names(&repeat).iter().all(|id| id.ends_with("-1-0")));
}

#[test]
fn forgotten_favourites_come_back_until_they_are_heard() {
    let store = Store::full();
    for song in 0..12 {
        for play in 0..3 {
            store.play(&format!("{song}-0-0"), NOW - (200 + play) * DAY, LENGTH);
        }
    }
    // Left early the last time, so it was not forgotten but dropped.
    store.play("11-0-0", NOW - 190 * DAY, 5_000);
    store.refresh(NOW);
    let forgotten = store.mix(MixKind::ForgottenFavourites);
    assert_eq!(forgotten.len(), 11);
    assert!(!names(&forgotten).contains(&"11-0-0"));
    let reason = Reason::PlayedButQuiet {
        plays: 3,
        days_silent: 200,
    };
    assert!(forgotten.iter().all(|(_, why)| *why == reason));

    store.play("3-0-0", NOW, LENGTH);
    store.refresh(NOW + 1);
    let left = store.mix(MixKind::ForgottenFavourites);
    assert_eq!(left.len(), 10);
    assert!(!names(&left).contains(&"3-0-0"));
}

#[test]
fn discovery_is_unheard_and_near_what_is_liked() {
    let store = Store::full();
    // Artists 0, 3, 6 and 9 play rock.
    for song in 0..8 {
        store.play(&format!("0-0-{song}"), NOW - 2 * DAY, LENGTH);
        store.play(&format!("3-0-{song}"), NOW - 2 * DAY, LENGTH);
    }
    store.refresh(NOW);
    let found = store.mix(MixKind::Discovery);
    for (row, reason) in &found {
        let artist = &row.artist_text;
        assert!(["Artist 0", "Artist 3", "Artist 6", "Artist 9"].contains(&artist.as_str()));
        assert!(!row.key.remote_id.starts_with("0-0"));
        match reason {
            Reason::SharesArtist(name) => assert_eq!(name, artist),
            Reason::SharesGenre(name) => assert_eq!(name, "Rock"),
            other => panic!("{other:?}"),
        }
    }

    // What is heard from it today stays until tomorrow.
    let first = found[0].0.key.remote_id.to_string();
    store.play(&first, NOW, LENGTH);
    store.refresh(NOW + 1);
    assert!(names(&store.mix(MixKind::Discovery)).contains(&first.as_str()));
    store.refresh(NOW + DAY);
    assert!(!names(&store.mix(MixKind::Discovery)).contains(&first.as_str()));

    let yours = store.mix(MixKind::ForYou);
    let known = yours
        .iter()
        .filter(|(_, why)| matches!(why, Reason::Played { .. }))
        .count();
    assert!(known >= 10 && known < yours.len(), "known and new: {known}");
}

#[test]
fn disliked_songs_are_left_out() {
    let store = Store::full();
    store.star(ItemKind::Artist, "2", NOW - DAY);
    for at in 0..6 {
        store.play("5-0-0", NOW - at * 60_000, 1_000);
    }
    store.refresh(NOW);
    for mix in store.list() {
        if mix.kind != MixKind::RandomAlbums {
            let songs = store.songs(mix.id);
            assert!(!names(&songs).contains(&"5-0-0"), "{:?}", mix.kind);
        }
    }
}

#[test]
fn unfinished_albums_are_whole_and_in_order() {
    let store = Store::full();
    store.play("2-1-0", NOW - 20 * DAY, LENGTH);
    store.play("2-1-1", NOW - 20 * DAY, LENGTH);
    store.play("4-0-0", NOW - DAY, LENGTH);
    store.refresh(NOW);
    let album = store.mix(MixKind::UnfinishedAlbums);
    let expected: Vec<String> = (0..TRACKS).map(|track| format!("2-1-{track}")).collect();
    assert_eq!(names(&album), expected);
    assert_eq!(album[0].1, Reason::UnfinishedAlbum { done: 2, of: 8 });
}

#[test]
fn an_artist_mix_finds_what_was_heard_in_the_same_sessions() {
    let store = Store::full();
    // Jazz with rock in three sessions. Nothing else joins artists 0 and 1.
    for session in 1..=3 {
        for song in 0..8 {
            let start = NOW - session * DAY + song * 300_000;
            store.play(&format!("0-0-{song}"), start, LENGTH);
            store.play(&format!("1-0-{song}"), start + 200_000, LENGTH);
        }
    }
    store.refresh(NOW);
    let mixes = store.list();
    let mix = mixes.iter().find(|mix| mix.subject == "Artist 0").unwrap();
    let together = Reason::HeardTogether { sessions: 3 };
    let with: Vec<_> = store
        .songs(mix.id)
        .into_iter()
        .filter(|(row, _)| row.artist_text == "Artist 1")
        .collect();
    assert!(!with.is_empty());
    assert!(with.iter().all(|(_, why)| *why == together), "{with:?}");
}

#[test]
fn a_recording_on_two_sources_comes_once() {
    let store = Store::full();
    store.add("away");
    store.refresh(NOW);
    for mix in store.list() {
        let mut counts: HashMap<i64, u32> = HashMap::new();
        for (row, _) in store.songs(mix.id) {
            *counts.entry(row.identity).or_default() += 1;
        }
        assert!(counts.values().all(|count| *count == 1), "{:?}", mix.kind);
    }
}

#[test]
fn mixes_follow_the_library() {
    let store = Store::full();
    store.refresh(NOW);
    assert!(!store.kinds().is_empty());
    // Mixes are no server playlists.
    let page = browse::Page {
        offset: 0,
        limit: 50,
    };
    let lists = store.db.read(|conn| playlists::list(conn, page)).unwrap();
    assert_eq!(lists.total, 0);
    store
        .db
        .write(|tx| sources::remove(tx, &SourceId::new("home").unwrap()))
        .unwrap();
    store.refresh(NOW);
    assert_eq!(store.kinds(), []);
    store.db.write(stats::rebuild).unwrap();
}

#[test]
fn what_was_added_lately_is_listed_by_album() {
    let store = Store::full();
    store
        .db
        .write(|tx| {
            // Album 3-1 was added track by track two days ago, and 3-0 a day before.
            tx.execute(
                "UPDATE track SET added_ms = ?1 + number WHERE remote_id LIKE '3-1-%'",
                [NOW - 2 * DAY],
            )?;
            tx.execute(
                "UPDATE track SET added_ms = ?1 - number WHERE remote_id LIKE '3-0-%'",
                [NOW - 3 * DAY],
            )?;
            Ok(())
        })
        .unwrap();
    store.refresh(NOW);
    let added = store.mix(MixKind::RecentlyAdded);
    let expected: Vec<String> = [1, 0]
        .iter()
        .flat_map(|album| (0..TRACKS).map(move |track| format!("3-{album}-{track}")))
        .collect();
    assert_eq!(names(&added), expected);
}
