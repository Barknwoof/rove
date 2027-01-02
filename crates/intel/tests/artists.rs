//! Similar and recommended artists over small libraries with known answers, and how long they take over a large one.

#![allow(clippy::unwrap_used)]

use rove_db::repo::plays::{self, NewPlay, Outcome};
use rove_db::repo::sources::{self, Source};
use rove_db::repo::{browse, catalogue, marks, similar};
use rove_db::{Database, rusqlite::params};
use rove_intel::artists::{self, Basis, Reason, Recommendations};
use rove_types::{
    Album, AlbumRef, Artist, ArtistCredit, CreditRole, ItemKey, ItemKind, SourceId, Track,
};
use tempfile::TempDir;

const DAY: i64 = 24 * 3_600_000;
const NOW: i64 = 1_000 * DAY;
const LENGTH: u64 = 200_000;

struct Store {
    _folder: TempDir,
    db: Database,
}

/// A song named after its number: by whom, of which genres.
type Song<'a> = (&'a [&'a str], &'a [&'a str]);

fn source(name: &str) -> SourceId {
    SourceId::new(name).unwrap()
}

fn key(from: &str, kind: ItemKind, id: &str) -> ItemKey {
    ItemKey::new(source(from), kind, id)
}

fn credits(from: &str, names: &[&str]) -> Vec<ArtistCredit> {
    let credit = |name: &&str| ArtistCredit {
        key: Some(key(from, ItemKind::Artist, name)),
        name: (*name).to_owned(),
        role: CreditRole::Main,
    };
    names.iter().map(credit).collect()
}

impl Store {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let db = Database::open(&folder.path().join("rove.db")).unwrap();
        Self {
            _folder: folder,
            db,
        }
    }

    /// A library at the source `home`.
    fn with(songs: &[Song<'_>]) -> Self {
        let store = Self::new();
        store.add("home", songs);
        store
    }

    fn add(&self, from: &str, songs: &[Song<'_>]) {
        let id = source(from);
        let mut tracks = Vec::new();
        let mut names = Vec::new();
        for (number, (by, genres)) in songs.iter().enumerate() {
            names.extend(by.iter().map(|name| (*name).to_owned()));
            tracks.push(Track {
                duration_ms: LENGTH,
                credits: credits(from, by),
                genres: genres.iter().map(|genre| (*genre).to_owned()).collect(),
                ..Track::new(
                    key(from, ItemKind::Track, &number.to_string()),
                    format!("Song {number}"),
                    by.join(", "),
                )
            });
        }
        self.db
            .write(move |tx| {
                sources::add(
                    tx,
                    &Source {
                        id: id.clone(),
                        kind: "test".to_owned(),
                        name: id.as_str().to_owned(),
                        config_json: "{}".to_owned(),
                        credential_ref: None,
                        enabled: true,
                    },
                )?;
                catalogue::batch(tx, &id, 1, |batch| {
                    for name in &names {
                        let key = ItemKey::new(id.clone(), ItemKind::Artist, name.as_str());
                        batch.artist(&Artist::new(key, name.as_str()), &name.to_lowercase())?;
                    }
                    for track in &tracks {
                        let text = format!("{} {}", track.title, track.artist_text);
                        batch.track(track, &text.to_lowercase())?;
                    }
                    Ok(())
                })
            })
            .unwrap();
    }

    /// An album of one song by its artist.
    fn album(&self, title: &str, by: &str, year: i32) {
        let album = Album {
            year: Some(year),
            credits: credits("home", &[by]),
            ..Album::new(key("home", ItemKind::Album, title), title, by)
        };
        let track = Track {
            duration_ms: LENGTH,
            credits: credits("home", &[by]),
            album: Some(AlbumRef {
                key: album.key.clone(),
                title: album.title.clone(),
            }),
            ..Track::new(key("home", ItemKind::Track, title), title, by)
        };
        self.db
            .write(move |tx| {
                catalogue::batch(tx, &source("home"), 1, |batch| {
                    batch.album(&album, &album.title)?;
                    batch.track(&track, &track.title)
                })
            })
            .unwrap();
    }

    fn run(&self, sql: &str) {
        let sql = sql.to_owned();
        self.db
            .write(move |tx| Ok(tx.execute_batch(&sql)?))
            .unwrap();
    }

    fn artist(&self, from: &str, name: &str) -> i64 {
        let sql = "SELECT r.id FROM artist r JOIN source s ON s.id = r.source_id
            WHERE s.uid = ?1 AND r.remote_id = ?2";
        self.db
            .read(|conn| Ok(conn.query_row(sql, [from, name], |row| row.get(0))?))
            .unwrap()
    }

    fn identity(&self, name: &str) -> i64 {
        let row = self.artist("home", name);
        let artist = self.db.read(|conn| browse::artist(conn, row)).unwrap();
        artist.unwrap().identity
    }

    /// Plays the song with this number at `home`.
    fn play(&self, song: usize, started_ms: i64, session_id: i64, outcome: Outcome) {
        let key = key("home", ItemKind::Track, &song.to_string());
        self.db
            .write(move |tx| {
                let row = browse::track_by_key(tx, &key)?.unwrap();
                let credits = plays::credits(tx, row.identity, Some(&key))?;
                let play = NewPlay {
                    uid: plays::new_uid(tx)?,
                    device_uid: "dev".to_owned(),
                    track_identity: row.identity,
                    album_identity: None,
                    artist_identity: credits.artist_identity,
                    title: row.title,
                    artist: row.artist_text,
                    album: None,
                    recording_mbid: None,
                    key: Some(key),
                    started_ms,
                    tz_offset_min: 0,
                    heard_ms: LENGTH,
                    duration_ms: LENGTH,
                    outcome,
                    session_id,
                    context: None,
                    origin: "rove".to_owned(),
                };
                plays::record(tx, &play)
            })
            .unwrap();
    }

    /// Plays songs to their end, each on its own.
    fn hear(&self, songs: &[usize]) {
        for (hour, song) in (1..).zip(songs) {
            let started = NOW - hour * 3_600_000;
            self.play(*song, started, started, Outcome::Completed);
        }
    }

    fn star(&self, name: &str) {
        let key = key("home", ItemKind::Artist, name);
        let set = move |tx: &rove_db::WriteTx<'_>| marks::set_starred(tx, &key, Some(1));
        assert!(self.db.write(set).unwrap());
    }

    fn similar(&self, name: &str) -> Vec<(String, f64, Vec<Reason>)> {
        let row = self.artist("home", name);
        let found = self.db.read(|conn| artists::similar(conn, row, 20));
        let found = found.unwrap().unwrap().into_iter();
        found
            .map(|one| (one.artist.name, one.score, one.reasons))
            .collect()
    }

    fn names(&self, name: &str) -> Vec<String> {
        self.similar(name).into_iter().map(|one| one.0).collect()
    }

    fn recommended(&self, limit: usize) -> Recommendations {
        self.db
            .read(|conn| artists::recommended(conn, NOW, limit))
            .unwrap()
    }
}

/// (who, near whom)
fn pairs(found: &Recommendations) -> Vec<(&str, &str)> {
    assert!(found.artists.iter().all(|one| !one.reasons.is_empty()));
    (found.artists.iter())
        .map(|one| (one.artist.name.as_str(), one.near.name.as_str()))
        .collect()
}

fn genre(name: &str) -> Reason {
    Reason::SharesGenre {
        name: name.to_owned(),
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn a_rare_genre_counts_for_more_than_a_common_one() {
    let store = Store::with(&[
        (&["Seed"], &["Dub Techno", "Electronic"]),
        (&["Rare"], &["dub-techno", "House"]),
        (&["Common"], &["Electronic", "House"]),
        (&["Else"], &["Electronic"]),
        (&["Other"], &["Folk"]),
    ]);
    let found = store.similar("Seed");
    let names: Vec<_> = found.iter().map(|one| one.0.as_str()).collect();
    // `Else` has nothing but the genre that `Common` has as well, but half is all that the seed shares of it.
    assert_eq!(names, ["Rare", "Common", "Else"]);
    assert_eq!(found[0].2, [genre("Dub Techno")]);
    assert_eq!(found[1].2, [genre("Electronic")]);
    // Two of five artists have the rare one and three the common one.
    let part = |artists: f64| artists::GENRE_WEIGHT * 0.5 * (1.0 - artists.ln() / 6_f64.ln());
    assert!(near(found[0].1, part(2.0)), "{}", found[0].1);
    assert!(near(found[1].1, part(3.0)), "{}", found[1].1);
}

#[test]
fn songs_sessions_and_playlists_together_are_reasons() {
    let store = Store::with(&[
        (&["Seed"], &[]),
        (&["Seed", "Guest"], &[]),
        (&["Evening"], &[]),
        (&["Once"], &[]),
        (&["Skipped"], &[]),
        (&["Listed"], &[]),
        (&["Alone"], &[]),
    ]);
    for day in [1, 2, 3] {
        let start = day * DAY;
        store.play(0, start, start, Outcome::Completed);
        store.play(2, start + 300_000, start, Outcome::Partial);
        store.play(4, start + 600_000, start, Outcome::Skipped);
    }
    store.play(3, DAY + 900_000, DAY, Outcome::Completed);
    store.run(
        "INSERT INTO playlist(id, uid, kind, name, updated_ms) VALUES (1, 'p', 'manual', 'Mine', 0),
           (2, 'g', 'generated', 'Made', 0);
         INSERT INTO playlist_item(playlist_id, position, identity_id, track_id, title, artist)
           SELECT 1, id, identity_id, id, title, artist_text FROM track WHERE remote_id IN ('0', '5')
           UNION ALL SELECT 2, id, identity_id, id, title, artist_text FROM track;",
    );
    let found = store.similar("Seed");
    let reasons: Vec<_> = found
        .iter()
        .map(|one| (one.0.as_str(), &one.2[..]))
        .collect();
    let (tracks, sessions, playlists) = (1, 3, 1);
    assert_eq!(
        reasons,
        [
            ("Guest", &[Reason::CreditedTogether { tracks }][..]),
            ("Evening", &[Reason::PlayedTogether { sessions }][..]),
            ("Listed", &[Reason::SamePlaylist { playlists }][..]),
        ]
    );
    assert!(near(found[0].1, artists::CREDIT_WEIGHT / 3.0));
    assert!(near(found[1].1, artists::SESSION_WEIGHT * 3.0 / 7.0));
    assert!(near(found[2].1, artists::PLAYLIST_WEIGHT / 2.0) && store.names("Alone").is_empty());
}

#[test]
fn years_decide_between_equals_but_bind_nobody() {
    let store = Store::with(&[
        (&["Seed"], &["Soul"]),
        (&["Late"], &["Soul"]),
        (&["Early"], &["Soul"]),
        (&["Stranger"], &["Metal"]),
    ]);
    for (title, by, year) in [
        ("A", "Seed", 1970),
        ("B", "Late", 2015),
        ("C", "Early", 1974),
        ("D", "Stranger", 1970),
    ] {
        store.album(title, by, year);
    }
    let found = store.similar("Seed");
    assert_eq!(store.names("Seed"), ["Early", "Late"]);
    assert!(near(found[0].1 - found[1].1, artists::YEAR_WEIGHT * 0.8));
}

#[test]
fn what_others_say_is_one_more_reason() {
    let store = Store::with(&[
        (&["Seed"], &["Soul"]),
        (&["Near"], &["Soul"]),
        (&["Far"], &[]),
    ]);
    let (seed, near_it, far) = (
        store.identity("Seed"),
        store.identity("Near"),
        store.identity("Far"),
    );
    let set = move |scores: Vec<(i64, f64)>| {
        move |tx: &rove_db::WriteTx<'_>| similar::set_artist_edges(tx, seed, "web", &scores, 1)
    };
    store.db.write(set(vec![(near_it, 0.1)])).unwrap();
    store.db.write(set(vec![(far, 1.0)])).unwrap();
    let signal = "web".to_owned();
    let found = store.similar("Seed");
    assert_eq!(found[0].0, "Far");
    assert_eq!(found[0].2, [Reason::Outside { signal }]);
    // The second answer took the place of the first.
    assert_eq!(found[1].2, [genre("Soul")]);
    assert!(store.db.write(set(vec![(far, 1.5)])).is_err());
}

#[test]
fn genres_found_online_fill_gaps() {
    let store = Store::with(&[
        (&["Seed"], &["Dub"]),
        (&["Tagged"], &["Rock"]),
        (&["Online"], &[]),
    ]);
    store.album("A", "Online", 2000);
    assert!(store.names("Seed").is_empty());
    let fact = |kind: &str, whose: &str, origin: &str, value: &str| {
        store.run(&format!(
            "INSERT INTO fact SELECT identity_id, 'genres', '{origin}', '{value}', 1, 0 FROM {kind}
             WHERE remote_id = '{whose}'"
        ));
    };
    let value = r#"[{"name":"Dub","key":"dub","votes":3}]"#;
    fact("artist", "Tagged", "musicbrainz", value);
    fact("album", "A", "broken", "not json");
    assert!(store.names("Seed").is_empty());
    fact("album", "A", "musicbrainz", value);
    assert_eq!(store.names("Seed"), ["Online"]);
}

#[test]
fn an_artist_at_two_sources_comes_once() {
    let songs: [Song<'_>; 2] = [(&["Seed"], &["Soul"]), (&["Near"], &["Soul"])];
    let store = Store::with(&songs);
    store.add("away", &songs);
    assert_eq!(store.names("Seed"), ["Near"]);

    // Two that turned out to be one.
    let store = Store::with(&[
        (&["Seed"], &["Soul"]),
        (&["Near"], &["Soul"]),
        (&["Near (UK)"], &["Soul"]),
    ]);
    let (kept, gone) = (store.identity("Near"), store.identity("Near (UK)"));
    store.play(0, DAY, DAY, Outcome::Completed);
    store.play(2, DAY + 1, DAY, Outcome::Completed);
    store.play(0, 2 * DAY, 2 * DAY, Outcome::Completed);
    store.play(2, 2 * DAY + 1, 2 * DAY, Outcome::Completed);
    store.run(&format!(
        "UPDATE identity SET merged_into = {kept} WHERE id = {gone}"
    ));
    let found = store.similar("Seed");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "Near");
    // Plays from before still count.
    assert!(found[0].2.contains(&Reason::PlayedTogether { sessions: 2 }));
}

#[test]
fn a_disabled_source_and_nobody_in_particular_are_left_out() {
    let store = Store::with(&[
        (&["Seed"], &["Soul"]),
        (&["Various Artists"], &["Soul"]),
        (&["Near"], &["Soul"]),
    ]);
    store.add("away", &[(&["Gone"], &["Soul"])]);
    assert_eq!(store.names("Seed"), ["Near", "Gone"]);
    store.run("UPDATE source SET enabled = 0 WHERE uid = 'away'");
    assert_eq!(store.names("Seed"), ["Near"]);
    assert!(store.names("Various Artists").is_empty());
    let gone = store.artist("away", "Gone");
    let found = store.db.read(|conn| artists::similar(conn, gone, 5));
    assert_eq!(found.unwrap(), None);
    store.hear(&[0]);
    assert_eq!(pairs(&store.recommended(5)), [("Near", "Seed")]);
}

#[test]
fn nothing_is_claimed_without_a_taste() {
    let found = Store::new().recommended(5);
    assert_eq!((found.basis, found.artists.len()), (Basis::Nothing, 0));

    let store = Store::with(&[(&["Seed"], &["Soul"]), (&["Near"], &["Soul"])]);
    assert_eq!(store.recommended(5).basis, Basis::Nothing);
    store.play(0, NOW - DAY, 1, Outcome::Skipped);
    assert_eq!(store.recommended(5).basis, Basis::Nothing);

    store.star("Seed");
    let found = store.recommended(5);
    assert_eq!(found.basis, Basis::Favourites);
    assert_eq!(pairs(&found), [("Near", "Seed")]);

    // A taste, but nobody close.
    let store = Store::with(&[(&["Seed"], &["Soul"]), (&["Far"], &["Metal"])]);
    store.hear(&[0]);
    let found = store.recommended(5);
    assert_eq!((found.basis, found.artists.len()), (Basis::Listening, 0));
}

#[test]
fn known_and_skipped_artists_are_not_recommended() {
    let store = Store::with(&[
        (&["Seed"], &["Soul"]),
        (&["Known"], &["Soul"]),
        (&["Starred"], &["Soul"]),
        (&["Skipped"], &["Soul"]),
        (&["Skipped Long Ago"], &["Soul"]),
        (&["New"], &["Soul"]),
    ]);
    store.hear(&[0, 0, 1, 1, 1]);
    store.star("Starred");
    store.play(3, NOW - DAY, 1, Outcome::Skipped);
    store.play(4, NOW - 200 * DAY, 2, Outcome::Skipped);
    let found = store.recommended(10);
    let mut names: Vec<_> = pairs(&found).into_iter().map(|pair| pair.0).collect();
    names.sort_unstable();
    assert_eq!(names, ["New", "Skipped Long Ago"]);
    assert_eq!(store.recommended(10), found);
}

#[test]
fn one_liked_artist_does_not_fill_the_list() {
    let store = Store::with(&[
        (&["Loved"], &["Soul"]),
        (&["Liked"], &["Folk"]),
        (&["Soul 1"], &["Soul"]),
        (&["Soul 2"], &["Soul"]),
        (&["Soul 3"], &["Soul"]),
        (&["Folk 1"], &["Folk"]),
        (&["Folk 2"], &["Folk"]),
        (&["Folk 3"], &["Folk"]),
    ]);
    store.hear(&[0, 0, 0, 1, 1]);
    let found = store.recommended(4);
    let near = |who| pairs(&found).iter().filter(|pair| pair.1 == who).count();
    assert_eq!(
        (near("Loved"), near("Liked")),
        (2, 2),
        "{:?}",
        pairs(&found)
    );
}

/// `cargo test --release -p rove-intel --test artists -- --ignored --nocapture`
#[test]
#[ignore = "takes a minute and only measures"]
#[allow(clippy::print_stdout)]
fn a_large_library_is_quick() {
    let store = Store::with(&[]);
    store.db.write(fill).unwrap();
    let time = |what: &str, work: &dyn Fn() -> usize| {
        for _ in 0..3 {
            let start = std::time::Instant::now();
            let found = work();
            println!("{what}: {found} in {:?}", start.elapsed());
        }
    };
    for artist in [1_i64, 2_500] {
        time(&format!("similar to {artist}"), &|| {
            let found = store.db.read(|conn| artists::similar(conn, artist, 30));
            found.unwrap().unwrap().len()
        });
    }
    time("recommended", &|| store.recommended(30).artists.len());
}

/// 5,000 artists with 20 songs each, and 500,000 plays that prefer the first artists.
fn fill(tx: &rove_db::WriteTx<'_>) -> Result<(), rove_db::DbError> {
    let mut seed = 1_u64;
    let mut pick = |range: u64| {
        seed =
            (seed.wrapping_mul(6_364_136_223_846_793_005)).wrapping_add(1_442_695_040_888_963_407);
        ((seed >> 33) % range) as i64
    };
    for id in 1..=5_000_i64 {
        tx.execute(
            "INSERT INTO identity(id, kind, match_key) VALUES (?1, 'artist', ?1)",
            [id],
        )?;
        tx.execute(
            "INSERT INTO artist(id, source_id, remote_id, identity_id, name, sort_name, generation)
             VALUES (?1, 1, ?1, ?1, 'Artist ' || ?1, ?1, 1)",
            [id],
        )?;
    }
    for id in 1..=300_i64 {
        tx.execute(
            "INSERT INTO genre VALUES (?1, 'Genre ' || ?1, 'genre ' || ?1)",
            [id],
        )?;
    }
    for id in 1..=10_000_i64 {
        let artist = (id - 1) / 2 + 1;
        tx.execute(
            "INSERT INTO identity(id, kind, match_key) VALUES (?1 + 10000, 'album', ?1)",
            [id],
        )?;
        tx.execute(
            "INSERT INTO album(id, source_id, remote_id, identity_id, title, sort_title, artist_text, year, generation)
             VALUES (?1, 1, ?1, ?1 + 10000, 'Album', 'album', 'Artist', ?2, 1)",
            [id, 1960 + pick(65)],
        )?;
        tx.execute("INSERT INTO album_artist VALUES (?1, ?2, 0)", [id, artist])?;
    }
    for id in 1..=100_000_i64 {
        let (artist, album) = ((id - 1) / 20 + 1, (id - 1) / 10 + 1);
        tx.execute(
            "INSERT INTO identity(id, kind, match_key, duration_ms) VALUES (?1 + 100000, 'track', ?1, 200000)",
            [id],
        )?;
        tx.execute(
            "INSERT INTO track(id, source_id, remote_id, identity_id, album_id, title, sort_title, artist_text,
               duration_ms, path, generation)
             VALUES (?1, 1, ?1, ?1 + 100000, ?2, 'A song of usual length', 'a song of usual length',
               'Some Artist', 200000, '/music/some artist/some album/a song of usual length.flac', 1)",
            [id, album],
        )?;
        tx.execute(
            "INSERT INTO track_artist VALUES (?1, ?2, 'main', 0)",
            [id, artist],
        )?;
        if pick(10) == 0 {
            tx.execute(
                "INSERT INTO track_artist VALUES (?1, ?2, 'main', 1)",
                [id, 1 + pick(5_000)],
            )?;
        }
        for genre in [artist % 20, artist % 280 + 20] {
            tx.execute("INSERT INTO track_genre VALUES (?1, ?2)", [id, genre + 1])?;
        }
    }
    let mut play = tx.prepare(
        "INSERT INTO play(uid, device_uid, track_identity, artist_identity, title, artist, album, started_ms,
           tz_offset_min, heard_ms, duration_ms, completed, skipped, session_id)
         VALUES (?1, 'dev', ?2 + 100000, ?3, 'A song of usual length', 'Some Artist', 'Some Album', ?4, 0,
           200000, 200000, ?5, 1 - ?5, ?6)",
    )?;
    for number in 0..500_000_i64 {
        let track = (pick(1_000) * pick(1_000) * pick(100_000) / 1_000_000) + 1;
        let started = NOW - (500_000 - number) * 170_000;
        let session = NOW - (500_000 - number / 20 * 20) * 170_000;
        let completed = i64::from(pick(8) > 0);
        play.execute(params![
            number,
            track,
            (track - 1) / 20 + 1,
            started,
            completed,
            session
        ])?;
    }
    rove_db::repo::stats::rebuild(tx)?;
    Ok(())
}
