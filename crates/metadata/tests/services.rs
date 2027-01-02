//! The services against a small server in the test. Names and ids are invented.
#![allow(clippy::unwrap_used)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rove_db::Database;
use rove_db::repo::facts::{self, Lookup, Origin};
use rove_db::repo::{browse, catalogue, sources};
use rove_metadata::{
    Cover, CoverSize, Endpoints, Outcome, Services, Song, Wanted, keep_lyrics, kept_lyrics,
    store_album,
};
use rove_types::{
    Album, AlbumRef, Artist, ArtistCredit, CreditRole, ErrorKind, ItemKey, ItemKind, SourceId,
    Track,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const RELEASE: &str = "11111111-1111-4111-8111-111111111111";
const GROUP: &str = "22222222-2222-4222-8222-222222222222";
const OTHER: &str = "33333333-3333-4333-8333-333333333333";
const ARTIST: &str = "44444444-4444-4444-8444-444444444444";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

struct Answer {
    status: u16,
    header: String,
    body: Vec<u8>,
}

fn answer(status: u16, body: impl Into<Vec<u8>>) -> Answer {
    Answer {
        status,
        header: String::new(),
        body: body.into(),
    }
}

fn ok(body: &Value) -> Answer {
    answer(200, body.to_string())
}

/// Gives prepared answers in order and keeps the first line and the headers of each request.
struct Server {
    url: String,
    asked: Arc<Mutex<Vec<(Instant, String)>>>,
}

impl Server {
    async fn start(answers: Vec<Answer>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<_>>> = Arc::default();
        let (log, mut answers) = (asked.clone(), VecDeque::from(answers));
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(stream.read_u8().await.unwrap());
                }
                let request = String::from_utf8(request).unwrap();
                log.lock().unwrap().push((Instant::now(), request));
                let answer = answers.pop_front().unwrap_or(answer(500, "no more"));
                let head = format!(
                    "HTTP/1.1 {} X\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    answer.status,
                    answer.header,
                    answer.body.len()
                );
                stream.write_all(head.as_bytes()).await.unwrap();
                stream.write_all(&answer.body).await.unwrap();
            }
        });
        Self { url, asked }
    }

    fn services(&self, pause: Duration) -> Services {
        Services::new(&Endpoints {
            musicbrainz: self.url.clone(),
            cover_art: self.url.clone(),
            lrclib: self.url.clone(),
            musicbrainz_pause: pause,
            lrclib_pause: pause,
            cover_art_pause: pause,
        })
        .unwrap()
    }

    /// The paths and queries that were asked for.
    fn paths(&self) -> Vec<String> {
        let asked = self.asked.lock().unwrap();
        (asked.iter())
            .map(|(_, request)| request.split(' ').nth(1).unwrap().to_owned())
            .collect()
    }
}

fn wanted() -> Wanted {
    Wanted {
        title: "Night \"Drive\" (Deluxe Edition)".to_owned(),
        artist: "The Lamps".to_owned(),
        tracks: 9,
        year: Some(1999),
    }
}

fn hit(release: &str, group: &str) -> Value {
    json!({"id": release, "score": 100, "title": "Night \"Drive\"", "date": "1999-02-03", "track-count": 9,
        "artist-credit": [{"name": "The Lamps", "artist": {"id": ARTIST, "name": "The Lamps"}}],
        "release-group": {"id": group, "primary-type": "Album"}})
}

fn release() -> Value {
    json!({"id": RELEASE, "title": "Night \"Drive\"", "date": "1999-02-03",
        "artist-credit": [{"name": "The Lamps", "joinphrase": "",
            "artist": {"id": ARTIST, "name": "The Lamps", "genres": [{"name": "rock", "count": 4}]}}],
        "label-info": [{"catalog-number": "X 1", "label": {"id": OTHER, "name": "Lantern"}}],
        "genres": [],
        "release-group": {"id": GROUP, "primary-type": "Album", "first-release-date": "1987-11",
            "genres": [{"name": "synth-pop", "count": 2}, {"name": "art rock", "count": 5}, {"name": "polka", "count": -1}]}})
}

fn found(outcome: Outcome) -> rove_metadata::AlbumInfo {
    match outcome {
        Outcome::Found(info) => *info,
        other => panic!("{other:?}"),
    }
}

const NO_PAUSE: Duration = Duration::ZERO;

#[tokio::test]
async fn an_id_from_the_tags_saves_the_search() {
    let server = Server::start(vec![ok(&release())]).await;
    let services = server.services(NO_PAUSE);
    let info = services.musicbrainz.album(Some(RELEASE), &wanted()).await;
    let info = found(info.unwrap());
    assert_eq!(info.release_group, GROUP);
    assert_eq!(info.original_year, Some(1987));
    assert_eq!(info.release_type.as_deref(), Some("album"));
    assert_eq!(info.label.as_deref(), Some("Lantern"));
    let genres: Vec<_> = info.genres.iter().map(|genre| &*genre.name).collect();
    assert_eq!(genres, ["art rock", "synth-pop"]);
    assert_eq!(info.artists[0].genres[0].name, "rock");
    let path =
        format!("/release/{RELEASE}?inc=release-groups+artist-credits+labels+genres&fmt=json");
    assert_eq!(server.paths(), [path]);
}

#[tokio::test]
async fn names_are_searched_and_nothing_else_is_sent() {
    let server = Server::start(vec![
        answer(404, "{}"),
        ok(&json!({"releases": [hit(RELEASE, GROUP)]})),
        ok(&release()),
    ])
    .await;
    let services = server.services(NO_PAUSE);
    let info = services.musicbrainz.album(Some(OTHER), &wanted()).await;
    let info = found(info.unwrap());
    assert!(info.confidence > 0.9 && info.confidence < 1.0);
    assert_eq!(info.label, None, "another edition can have another label");
    let paths = server.paths();
    assert_eq!(
        paths[1],
        "/release?query=release%3A%22Night+%5C%22Drive%5C%22%22+AND+artist%3A%22The+Lamps%22&limit=25&fmt=json"
    );
    for (_, request) in &*server.asked.lock().unwrap() {
        let mut names: Vec<String> = (request.lines().skip(1))
            .filter_map(|line| Some(line.split_once(':')?.0.to_lowercase()))
            .collect();
        names.sort();
        assert!(request.to_lowercase().contains("user-agent: rove/"));
        assert_eq!(names, ["accept", "host", "user-agent"]);
    }
}

#[tokio::test]
async fn two_albums_that_fit_alike_are_left_alone() {
    let hits = json!({"releases": [hit(RELEASE, GROUP), hit(OTHER, OTHER)]});
    let server = Server::start(vec![ok(&hits), ok(&json!({"releases": []}))]).await;
    let musicbrainz = server.services(NO_PAUSE).musicbrainz;
    let outcome = musicbrainz.album(None, &wanted()).await.unwrap();
    assert_eq!(outcome, Outcome::Unsure);
    let outcome = musicbrainz.album(None, &wanted()).await.unwrap();
    assert_eq!(outcome, Outcome::Nothing);
    let unnamed = Wanted::default();
    let outcome = musicbrainz.album(None, &unnamed).await.unwrap();
    assert_eq!(outcome, Outcome::Nothing);
    assert_eq!(server.paths().len(), 2);
}

#[tokio::test]
async fn requests_keep_their_distance_also_when_one_is_repeated() {
    let pause = Duration::from_millis(300);
    let busy = || answer(503, "");
    let server = Server::start(vec![busy(), ok(&release()), ok(&release())]).await;
    let musicbrainz = server.services(pause).musicbrainz;
    let none = Wanted::default();
    let (first, second) = tokio::join!(
        musicbrainz.album(Some(RELEASE), &none),
        musicbrainz.album(Some(GROUP), &none)
    );
    assert!(first.is_ok() && second.is_ok());
    let asked = server.asked.lock().unwrap();
    assert_eq!(asked.len(), 3);
    for pair in asked.windows(2) {
        // A little less, because the time is taken at the other end.
        assert!(pair[1].0 - pair[0].0 > pause * 8 / 10);
    }
}

#[tokio::test]
async fn nonsense_is_an_error_and_not_an_answer() {
    let server = Server::start(vec![answer(200, "<html>"), answer(200, "<html>")]).await;
    let services = server.services(NO_PAUSE);
    let error = services.musicbrainz.album(None, &wanted()).await;
    assert_eq!(error.unwrap_err().kind, ErrorKind::BadResponse);
    let cover = Cover::Release(RELEASE.to_owned());
    let error = services.cover_art.front(&cover, CoverSize::Small).await;
    assert_eq!(error.unwrap_err().kind, ErrorKind::BadResponse);
}

#[tokio::test]
async fn a_cover_is_fetched_from_where_the_archive_points() {
    let images = Server::start(vec![answer(200, PNG)]).await;
    let moved = Answer {
        status: 307,
        header: format!("Location: {}/image\r\n", images.url),
        body: Vec::new(),
    };
    let server = Server::start(vec![moved, answer(404, "")]).await;
    let archive = server.services(NO_PAUSE).cover_art;
    let cover = Cover::parse(&format!("release-group/{GROUP}")).unwrap();
    let image = archive.front(&cover, CoverSize::for_px(300)).await.unwrap();
    assert_eq!(image.as_deref(), Some(PNG));
    let none = archive.front(&cover, CoverSize::Large).await.unwrap();
    assert_eq!(none, None);
    let path = |size| format!("/release-group/{GROUP}/front-{size}");
    assert_eq!(server.paths(), [path(500), path(1200)]);
    for bad in ["release/x", "artist/../x", "release", ""] {
        assert_eq!(Cover::parse(bad), None);
    }
}

fn song() -> Song {
    Song {
        title: "Dim".to_owned(),
        artist: "The Lamps".to_owned(),
        album: Some("Night".to_owned()),
        duration_ms: 200_400,
    }
}

#[tokio::test]
async fn lyrics_are_found_by_song_and_else_by_search() {
    let entry = |duration: f64, synced: Value| {
        json!({"trackName": "Dim", "artistName": "the lamps", "albumName": "Nights", "duration": duration,
            "instrumental": false, "plainLyrics": "la", "syncedLyrics": synced})
    };
    let hits = json!([
        entry(260.0, json!("[00:01.00]wrong length")),
        entry(200.0, Value::Null),
        entry(201.9, json!("[00:01.00]la"))
    ]);
    let server = Server::start(vec![
        ok(&entry(200.0, json!("[00:02.00]la"))),
        answer(404, "{}"),
        ok(&hits),
        ok(&json!({"instrumental": true, "plainLyrics": null, "syncedLyrics": null})),
    ])
    .await;
    let lrclib = server.services(NO_PAUSE).lrclib;
    let mut texts = Vec::new();
    for _ in 0..3 {
        texts.push(lrclib.lyrics(&song()).await.unwrap());
    }
    assert_eq!(
        texts,
        [
            Some("[00:02.00]la".to_owned()),
            Some("[00:01.00]la".to_owned()),
            None
        ]
    );
    assert_eq!(
        server.paths()[..3],
        [
            "/get?track_name=Dim&artist_name=The+Lamps&duration=200&album_name=Night",
            "/get?track_name=Dim&artist_name=The+Lamps&duration=200&album_name=Night",
            "/search?track_name=Dim&artist_name=The+Lamps",
        ]
    );
    let unknown = Song {
        duration_ms: 0,
        ..song()
    };
    assert_eq!(lrclib.lyrics(&unknown).await.unwrap(), None);
}

/// One album of one artist with one track, without year, genre and cover.
fn library(db: &Database) {
    let home = SourceId::new("home").unwrap();
    db.write(move |tx| {
        let source = sources::Source {
            id: home.clone(),
            kind: "test".to_owned(),
            name: "Home".to_owned(),
            config_json: "{}".to_owned(),
            credential_ref: None,
            enabled: true,
        };
        sources::add(tx, &source)?;
        let key = |kind, id: &str| ItemKey::new(home.clone(), kind, id);
        catalogue::batch(tx, &home, 1, |rows| {
            rows.artist(&Artist::new(key(ItemKind::Artist, "r"), "the lamps"), "")?;
            let mut album = Album::new(key(ItemKind::Album, "a"), "Night Drive", "The Lamps");
            album.credits.push(ArtistCredit {
                key: Some(key(ItemKind::Artist, "r")),
                name: "The Lamps".to_owned(),
                role: CreditRole::Main,
            });
            rows.album(&album, "")?;
            let mut track = Track::new(key(ItemKind::Track, "t"), "Dim", "The Lamps");
            track.album = Some(AlbumRef {
                key: album.key,
                title: album.title,
            });
            rows.track(&track, "")
        })
    })
    .unwrap();
}

#[tokio::test]
async fn what_was_found_is_kept_and_can_be_forgotten() {
    let folder = tempfile::tempdir().unwrap();
    let db = Database::open(&folder.path().join("rove.db")).unwrap();
    library(&db);
    let open = db
        .read(|conn| facts::albums_to_look_up(conn, 5, 10))
        .unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!((open[0].tracks, &*open[0].title), (1, "Night Drive"));
    let covers = |now| db.read(|conn| facts::albums_without_cover(conn, now, 10));
    assert_eq!(covers(5).unwrap(), [], "no id to ask with yet");

    let server = Server::start(vec![ok(&release())]).await;
    let musicbrainz = server.services(NO_PAUSE).musicbrainz;
    let info = found(musicbrainz.album(Some(RELEASE), &wanted()).await.unwrap());
    let album = open[0].clone();
    db.write(move |tx| {
        store_album(tx, album.identity, &info, 5)?;
        let (from, key) = (Origin::MusicBrainz, album.lookup_key());
        facts::note_lookup(tx, from, &key, Lookup::Found, None)
    })
    .unwrap();

    let album = open[0].identity;
    let text = |field| db.read(|conn| facts::text(conn, album, field)).unwrap();
    assert_eq!(text(facts::ORIGINAL_YEAR).as_deref(), Some("1987"));
    assert_eq!(text(facts::LABEL).as_deref(), Some("Lantern"));
    let genres = db.read(|conn| facts::genres(conn, album)).unwrap();
    assert_eq!(genres, ["art rock", "synth-pop"]);
    let artist = db
        .read(|conn| facts::artists_of_album(conn, album))
        .unwrap();
    let genres = db.read(|conn| facts::genres(conn, artist[0].identity));
    assert_eq!(genres.unwrap(), ["rock"]);
    // As other crates join it with their genres.
    let keys: String = db
        .read(|conn| {
            let sql =
                "SELECT group_concat(j.value ->> 'key') FROM fact f, json_each(f.value_json) j
                WHERE f.identity_id = ?1 AND f.field = 'genres'";
            Ok(conn.query_row(sql, [album], |row| row.get(0))?)
        })
        .unwrap();
    assert_eq!(keys, "art rock,synth pop");

    let still_open = |now| db.read(|conn| facts::albums_to_look_up(conn, now, 10));
    assert_eq!(still_open(i64::MAX).unwrap(), []);
    assert_eq!(covers(5).unwrap()[0].release_group.as_deref(), Some(GROUP));
    let key = open[0].lookup_key();
    db.write(move |tx| {
        let from = Origin::CoverArtArchive;
        facts::note_lookup(tx, from, &key, Lookup::Nothing, Some(100))
    })
    .unwrap();
    assert_eq!(covers(99).unwrap(), []);
    assert_eq!(covers(100).unwrap().len(), 1);

    db.write(|tx| facts::forget(tx, Origin::MusicBrainz))
        .unwrap();
    assert_eq!(still_open(5).unwrap(), open);
    assert_eq!(text(facts::LABEL), None);
    let page = browse::Page {
        offset: 0,
        limit: 10,
    };
    let albums = db.read(|conn| browse::albums(conn, browse::AlbumOrder::Title, page));
    assert_eq!(albums.unwrap().rows[0].title, "Night Drive");
}

#[test]
fn lyrics_are_kept_for_a_recording() {
    let folder = tempfile::tempdir().unwrap();
    let db = Database::open(&folder.path().join("rove.db")).unwrap();
    library(&db);
    let order = browse::TrackOrder::Title;
    let track = db.read(|conn| browse::all_tracks(conn, order)).unwrap()[0].identity;
    let kept = || db.read(|conn| kept_lyrics(conn, track)).unwrap();
    assert_eq!(kept(), None);
    db.write(move |tx| keep_lyrics(tx, track, "[00:01.00]la", 1))
        .unwrap();
    assert!(kept().unwrap().synced);
    db.write(|tx| facts::forget(tx, Origin::Lrclib)).unwrap();
    assert_eq!(kept(), None);
}
