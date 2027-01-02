//! The provider against a server that runs in the test.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{API_KEY, Kind, PASSWORD, Server, USER, file, password, provider};
use rove_net::ClientConfig;
use rove_provider::{
    ByteStream, Cursor, ErrorKind, PlayReport, PlayState, Playback, PlayingNow, PlaylistEdit,
    Provider, ProviderError, Quality, ScanKind, SearchHits, SearchLimits, StreamRequest,
    StreamStart,
};
use rove_subsonic::{Login, SubsonicProvider};
use rove_testkit::contract::{self, Options};
use rove_types::{CreditRole, Item, ItemKey, ItemKind, Secret, SourceId};

fn key(provider: &SubsonicProvider, kind: ItemKind, id: &str) -> ItemKey {
    ItemKey::new(provider.descriptor().source.clone(), kind, id)
}

const FIRST_SCAN: &str = "2027-01-02T09:11:06.450460453+05:30";

/// A whole scan, in batches of `limit`.
async fn scan(provider: &SubsonicProvider, limit: u32) -> Result<Vec<Item>, ProviderError> {
    let (mut items, mut cursor): (_, Option<Cursor>) = (Vec::new(), None);
    for _ in 0..100 {
        let batch = provider.catalogue().changes(cursor, limit).await?;
        items.extend(batch.items);
        if !batch.more {
            return Ok(items);
        }
        cursor = Some(batch.next);
    }
    panic!("the scan does not end");
}

fn ids(items: &[Item]) -> Vec<&str> {
    let mut ids: Vec<_> = items.iter().map(|item| &*item.key().remote_id).collect();
    ids.sort_unstable();
    ids
}

const EVERYTHING: [&str; 11] = [
    "al1", "al2", "ar1", "ar2", "ar3", "so0", "so1", "so2", "so3", "so4", "so5",
];

async fn open(
    provider: &SubsonicProvider,
    id: &str,
    start: StreamStart,
    quality: Quality,
) -> Result<Box<dyn ByteStream>, ProviderError> {
    let Playback::Stream(source) = provider.playback() else {
        panic!("not a stream")
    };
    let track = key(provider, ItemKind::Track, id);
    source.open(&track, StreamRequest { start, quality }).await
}

async fn read(body: &mut dyn ByteStream) -> Vec<u8> {
    let (mut bytes, mut buf) = (Vec::new(), [0; 1000]);
    loop {
        match body.read(&mut buf).await.unwrap() {
            0 => return bytes,
            count => bytes.extend_from_slice(&buf[..count]),
        }
    }
}

fn mp3() -> Quality {
    Quality::Transcode {
        codec: "mp3".into(),
        max_kbps: 192,
    }
}

#[tokio::test]
async fn every_kind_of_server_passes_the_contract() {
    let kinds = [
        ("plain", Kind::plain()),
        ("open", Kind::open()),
        (
            "small pages",
            Kind {
                page_cap: 2,
                ..Kind::open()
            },
        ),
        (
            "no ranges",
            Kind {
                no_ranges: true,
                ..Kind::plain()
            },
        ),
        (
            "private extensions",
            Kind {
                private_extensions: true,
                ..Kind::open()
            },
        ),
    ];
    for (name, kind) in kinds {
        let has_lyrics = kind.extensions.contains(&"songLyrics");
        let server = Server::start(kind).await;
        let options = Options {
            canaries: vec![USER.to_owned(), PASSWORD.to_owned(), "127.0.0.1".to_owned()],
            ..Options::default()
        };
        let provider = server.provider();
        let checks = contract::check(&provider, &options);
        let report = tokio::time::timeout(Duration::from_secs(30), checks).await;
        let report = report.expect("no call hangs");
        assert_eq!(report.violations, [], "{name}");
        let skipped: Vec<_> = report.skipped.iter().map(|skipped| skipped.part).collect();
        let expected: &[&str] = if has_lyrics { &[] } else { &["lyrics"] };
        assert_eq!(skipped, expected, "{name}");
    }
}

#[tokio::test]
async fn a_scan_finds_everything_on_every_kind_of_server() {
    let odd = Kind {
        no_empty_search: true,
        ..Kind::open()
    };
    for kind in [Kind::plain(), Kind::open(), odd] {
        for limit in [1, 3, 1000] {
            let server = Server::start(kind.clone()).await;
            let items = scan(&server.provider(), limit).await.unwrap();
            assert_eq!(ids(&items), EVERYTHING);
        }
    }
}

#[tokio::test]
async fn a_library_without_news_is_not_read_again() {
    async fn run(provider: &SubsonicProvider, mut after: Option<Cursor>) -> (usize, Cursor) {
        let mut items = 0;
        loop {
            let batch = provider.catalogue().changes(after, 4).await.unwrap();
            items += batch.items.len();
            if !batch.more {
                return (items, batch.next);
            }
            after = Some(batch.next);
        }
    }
    let last_scan = Arc::new(Mutex::new(FIRST_SCAN));
    let server = Server::start(Kind {
        last_scan: Some(last_scan.clone()),
        ..Kind::open()
    })
    .await;
    let provider = server.provider();
    let (all, end) = run(&provider, None).await;
    assert!(all > 0);
    let asked = server.count("search3");
    let (none, end) = run(&provider, Some(end)).await;
    assert_eq!((none, server.count("search3")), (0, asked));

    *last_scan.lock().unwrap() = "2027-01-02T10:00:00Z";
    let (again, end) = run(&provider, Some(end)).await;
    assert_eq!(again, all);

    // While the server scans, nothing is sure, also not for the next time.
    *last_scan.lock().unwrap() = "now";
    let (again, end) = run(&provider, Some(end)).await;
    assert_eq!(again, all);
    *last_scan.lock().unwrap() = "2027-01-02T10:00:00Z";
    assert_eq!(run(&provider, Some(end)).await.0, all);
}

#[tokio::test]
async fn a_scan_during_which_the_library_changed_removes_nothing() {
    for (during, after, last) in [
        (FIRST_SCAN, FIRST_SCAN, ScanKind::Full),
        (FIRST_SCAN, "2027-01-02T10:00:00Z", ScanKind::Incremental),
        (FIRST_SCAN, "now", ScanKind::Incremental),
        ("now", "2027-01-02T10:00:00Z", ScanKind::Incremental),
    ] {
        let last_scan = Arc::new(Mutex::new(during));
        let server = Server::start(Kind {
            last_scan: Some(last_scan.clone()),
            ..Kind::open()
        })
        .await;
        let provider = server.provider();
        let mut batch = provider.catalogue().changes(None, 4).await.unwrap();
        *last_scan.lock().unwrap() = after;
        while batch.more {
            assert_eq!(batch.scan, ScanKind::Full);
            let next = provider.catalogue().changes(Some(batch.next), 4).await;
            batch = next.unwrap();
        }
        assert_eq!(batch.scan, last, "{during} {after}");
        // The next run reads everything again if something changed.
        let next = provider.catalogue().changes(Some(batch.next), 4).await;
        assert_eq!(next.unwrap().items.is_empty(), last == ScanKind::Full);
    }
}

#[tokio::test]
async fn a_server_that_repeats_a_page_does_not_keep_rove_busy() {
    let server = Server::start(Kind {
        stuck: true,
        ..Kind::open()
    })
    .await;
    let error = scan(&server.provider(), 2).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::BadResponse);
}

#[tokio::test]
async fn records_keep_what_the_server_knows() {
    let server = Server::start(Kind::open()).await;
    let provider = server.provider();
    let track = key(&provider, ItemKind::Track, "so0");
    let Item::Track(track) = provider.catalogue().item(&track).await.unwrap() else {
        panic!("not a track")
    };
    assert_eq!(
        (track.title.as_str(), track.duration_ms),
        ("Song 0", 180_000)
    );
    assert_eq!(track.sort_title.as_deref(), Some("song 0"));
    assert_eq!((track.disc, track.number, track.bpm), (1, Some(1), None));
    assert_eq!(track.genres, ["Electronic", "Night"]);
    assert_eq!(track.moods, ["calm"]);
    assert_eq!(track.format.codec.as_deref(), Some("flac"));
    assert_eq!(track.format.sample_rate_hz, Some(96_000));
    assert_eq!(track.format.bit_depth, Some(24));
    assert_eq!(track.replay_gain.track_gain, Some(-3.2));
    assert_eq!(track.replay_gain.album_gain, None);
    assert!(track.recording_mbid.is_some() && track.starred_ms.is_none());
    assert_eq!(track.added_ms, Some(1_798_873_568_690));
    let roles: Vec<_> = track.credits.iter().map(|credit| credit.role).collect();
    assert_eq!(roles, [CreditRole::Main, CreditRole::Composer]);

    let album = key(&provider, ItemKind::Album, "al2");
    let Item::Album(album) = provider.catalogue().item(&album).await.unwrap() else {
        panic!("not an album")
    };
    assert_eq!(
        (album.title.as_str(), album.artist_text.as_str()),
        ("B Sides", "Kōji")
    );
    assert_eq!((album.year, album.original_year), (Some(2019), Some(1999)));
    assert_eq!(album.release_type.as_deref(), Some("ep"));
    assert_eq!(album.label.as_deref(), Some("Lamp"));
    assert_eq!(album.rating.map(|rating| rating.stars()), Some(4));
    assert!(album.starred_ms.is_some() && album.release_mbid.is_none());
}

#[tokio::test]
async fn a_wrong_password_is_sent_once() {
    let server = Server::start(Kind::open()).await;
    let provider = server.provider_with(password("wrong"));
    // All at once, as when the app starts.
    let calls = (0..8).map(|_| provider.catalogue().changes(None, 10));
    for answer in futures_util::future::join_all(calls).await {
        assert_eq!(answer.unwrap_err().kind, ErrorKind::AuthRejected);
    }
    let later = open(&provider, "so0", StreamStart::Byte(0), Quality::Original).await;
    assert_eq!(later.err().unwrap().kind, ErrorKind::AuthRejected);
    assert_eq!(server.count("ping"), 1);
    assert_eq!(server.count("search3") + server.count("stream"), 0);

    // Only a probe, which stands for the user's wish, asks again.
    assert!(provider.probe().await.is_err());
    assert_eq!(server.count("ping"), 2);
}

#[tokio::test]
async fn a_login_stays_out_of_addresses_if_the_server_takes_forms() {
    let server = Server::start(Kind::open()).await;
    scan(&server.provider(), 10).await.unwrap();
    for seen in server.seen() {
        let asks_for_extensions = seen.endpoint == "getOpenSubsonicExtensions";
        assert_eq!(seen.method == "GET", asks_for_extensions, "{seen:?}");
        assert!(!seen.target.contains("t="), "{seen:?}");
        assert!(!asks_for_extensions || !seen.values.contains_key("u"));
    }
    // Every request has its own salt, and none has the password.
    let salts: Vec<_> = server
        .seen()
        .into_iter()
        .filter_map(|mut seen| seen.values.remove("s"))
        .collect();
    let different: std::collections::HashSet<_> = salts.iter().collect();
    assert_eq!(different.len(), salts.len());
    assert!(
        !server
            .seen()
            .iter()
            .any(|seen| seen.values.contains_key("p"))
    );
}

#[tokio::test]
async fn an_api_key_works_where_the_server_knows_it() {
    let login = |key: &str| Login::ApiKey(Secret::new(key.to_owned()));
    let server = Server::start(Kind::open()).await;
    let items = scan(&server.provider_with(login(API_KEY)), 100)
        .await
        .unwrap();
    assert_eq!(ids(&items), EVERYTHING);
    let refused = server.provider_with(login("old")).probe().await;
    assert_eq!(refused.unwrap_err().kind, ErrorKind::AuthRejected);

    let server = Server::start(Kind::plain()).await;
    let unknown = server.provider_with(login(API_KEY)).probe().await;
    assert_eq!(unknown.unwrap_err().kind, ErrorKind::Unsupported);
}

#[tokio::test]
async fn a_probe_reports_the_server() {
    let server = Server::start(Kind::open()).await;
    let found = server.provider().probe().await.unwrap();
    assert_eq!(found.server.as_deref(), Some("navidrome 0.66.0"));
    assert!(found.supports("formPost", 1));
    let server = Server::start(Kind::plain()).await;
    let found = server.provider().probe().await.unwrap();
    assert_eq!((found.server, found.extensions), (None, Vec::new()));
}

#[tokio::test]
async fn a_server_that_was_away_is_asked_again() {
    let provider = provider("http://127.0.0.1:1", password(PASSWORD));
    for _ in 0..2 {
        let error = provider.probe().await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Offline);
    }
}

#[tokio::test]
async fn a_transcode_starts_at_a_time() {
    let server = Server::start(Kind::open()).await;
    let provider = server.provider();
    let mut body = open(&provider, "so0", StreamStart::TimeMs(61_900), mp3())
        .await
        .unwrap();
    assert_eq!(body.info().start, StreamStart::TimeMs(61_000));
    assert!(body.info().transcoded && !body.info().ranged);
    assert_eq!(read(body.as_mut()).await, b"mp3 from 61");

    let server = Server::start(Kind::plain()).await;
    let provider = server.provider();
    let refused = open(&provider, "so0", StreamStart::TimeMs(61_900), mp3()).await;
    assert_eq!(refused.err().unwrap().kind, ErrorKind::Unsupported);
    assert!(
        open(&provider, "so0", StreamStart::TimeMs(0), mp3())
            .await
            .is_ok()
    );
}

/// The server sends the whole file and says nothing. Rove must not believe it is a minute in.
#[tokio::test]
async fn a_stored_file_in_place_of_a_transcode_is_noticed() {
    let server = Server::start(Kind::open()).await;
    let flac = Quality::Transcode {
        codec: "flac".into(),
        max_kbps: 0,
    };
    let provider = server.provider();
    let mut body = open(&provider, "so1", StreamStart::TimeMs(60_000), flac)
        .await
        .unwrap();
    assert_eq!(body.info().start, StreamStart::Byte(0));
    assert!(!body.info().transcoded);
    assert_eq!(read(body.as_mut()).await, file(1));
}

#[test]
fn addresses_are_checked() {
    let config = || rove_net::ClientConfig::new("home");
    let source = || rove_types::SourceId::new("home").unwrap();
    for bad in [
        "",
        "music.example",
        "ftp://h",
        "http://h/?a=b",
        "http://me:pw@h",
    ] {
        let provider = SubsonicProvider::new(source(), bad, password("x"), config());
        assert_eq!(provider.unwrap_err().kind, ErrorKind::Unsupported, "{bad}");
    }
}

#[tokio::test]
async fn plays_arrive_with_their_times_and_a_status_never_counts() {
    for (kind, status) in [
        (Kind::plain(), "scrobble"),
        (Kind::open(), "reportPlayback"),
    ] {
        let server = Server::start(kind).await;
        let provider = server.provider();
        let reports = provider.features().play_reports.unwrap();
        let track = |id| key(&provider, ItemKind::Track, id);
        let play = |id, started_ms| PlayReport {
            track: track(id),
            started_ms,
        };
        reports
            .submit(&[play("so1", 1000), play("so0", 2000)])
            .await
            .unwrap();
        let sent = server.seen().pop().unwrap();
        let wanted = [
            "submission=true",
            "id=so1",
            "time=1000",
            "id=so0",
            "time=2000",
        ];
        let sent: Vec<_> = (sent
            .pairs
            .iter()
            .map(|(name, value)| format!("{name}={value}")))
        .filter(|pair| wanted.contains(&&**pair))
        .collect();
        assert_eq!(sent, wanted);

        let before = server.seen().len();
        for state in [PlayState::Playing, PlayState::Stopped] {
            let track = track("so2");
            let status = PlayingNow {
                track,
                state,
                position_ms: 5,
            };
            reports.playing_now(status).await.unwrap();
        }
        let told = server.seen().split_off(before);
        // The plain API has no word for the end.
        assert_eq!(told.len(), if status == "scrobble" { 1 } else { 2 });
        for told in told {
            assert_eq!(told.endpoint, status);
            let quiet = [("submission", "false"), ("ignoreScrobble", "true")];
            let value = |name: &str| told.values.get(name).map(String::as_str);
            assert!(quiet.iter().any(|(name, off)| value(name) == Some(*off)));
        }
    }
}

#[tokio::test]
async fn only_what_can_be_rated_and_found_is_asked_for() {
    let plain = Server::start(Kind::plain()).await;
    let provider = plain.provider();
    let features = provider.features();
    let album = key(&provider, ItemKind::Album, "al1");
    let rated = features.ratings.unwrap().set_rating(&album, None).await;
    assert_eq!(rated.unwrap_err().kind, ErrorKind::Unsupported);
    assert_eq!(plain.count("setRating"), 0);
    features
        .favourites
        .unwrap()
        .set_favourite(&album, false)
        .await
        .unwrap();
    let album = provider.catalogue().item(&album).await.unwrap();
    assert!(matches!(album, Item::Album(album) if album.starred_ms.is_none()));

    // An empty search would bring the whole library.
    let limits = SearchLimits {
        tracks: 9,
        albums: 9,
        artists: 9,
    };
    for text in ["", " \t", "\"\""] {
        let hits = features.search.unwrap().search(text, limits).await;
        assert_eq!(hits.unwrap(), SearchHits::default());
    }
    assert_eq!(plain.count("search3"), 0);
}

#[tokio::test]
async fn long_playlists_arrive_whole_also_in_addresses() {
    for (kind, most) in [(Kind::plain(), 100), (Kind::open(), 250)] {
        let server = Server::start(kind).await;
        let provider = server.provider();
        let playlists = provider.features().playlists.unwrap();
        let songs: Vec<_> = (0..250)
            .map(|at| key(&provider, ItemKind::Track, &format!("so{}", at % 6)))
            .collect();
        let created = playlists.create("Long", &songs).await.unwrap();
        let held = async || {
            let held = playlists.tracks(&created.key).await.unwrap();
            held.into_iter().map(|track| track.key).collect::<Vec<_>>()
        };
        assert_eq!(held().await, songs);
        let backwards: Vec<_> = songs.iter().rev().cloned().collect();
        playlists
            .replace_tracks(&created.key, &backwards)
            .await
            .unwrap();
        assert_eq!(held().await, backwards);
        playlists.replace_tracks(&created.key, &[]).await.unwrap();
        assert!(held().await.is_empty());
        let seen = server.seen();
        let longest = seen.iter().map(|seen| {
            let songs = seen
                .pairs
                .iter()
                .filter(|(name, _)| name.starts_with("song"));
            songs.count()
        });
        assert_eq!(longest.max(), Some(most));
    }
}

#[tokio::test]
async fn the_song_that_was_seen_is_removed_also_after_a_film() {
    let server = Server::start(Kind::plain()).await;
    let provider = server.provider();
    let playlists = provider.features().playlists.unwrap();
    let keys = ["film", "so0", "so1", "so2"].map(|id| key(&provider, ItemKind::Track, id));
    let list = playlists.create("Mixed", &keys).await.unwrap().key;
    let count = async || playlists.list().await.unwrap()[0].track_count;
    let edit = PlaylistEdit {
        remove: vec![0, 2],
        ..PlaylistEdit::default()
    };
    playlists.edit(&list, edit).await.unwrap();
    let left = playlists.tracks(&list).await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].key, keys[2]);
    assert_eq!(count().await, Some(2), "the film stays");
    playlists.replace_tracks(&list, &[]).await.unwrap();
    assert_eq!(count().await, Some(0));
}

#[tokio::test]
async fn a_playlist_may_be_longer_than_other_answers() {
    let server = Server::start(Kind::open()).await;
    let mut http = ClientConfig::new("home");
    http.use_env_proxy = false;
    http.max_body_bytes = 50_000;
    let source = SourceId::new("home").unwrap();
    let provider = SubsonicProvider::new(source, &server.url, password(PASSWORD), http).unwrap();
    let playlists = provider.features().playlists.unwrap();
    let songs = vec![key(&provider, ItemKind::Track, "so0"); 250];
    let list = playlists.create("Long", &songs).await.unwrap().key;
    assert_eq!(playlists.tracks(&list).await.unwrap().len(), 250);
}

#[tokio::test]
async fn playlists_of_others_and_smart_ones_cannot_be_changed() {
    let server = Server::start(Kind::open()).await;
    let provider = server.provider();
    let playlists = provider.features().playlists.unwrap();
    playlists.create("Mine", &[]).await.unwrap();
    let list = playlists.list().await.unwrap();
    let editable: Vec<_> = list
        .iter()
        .map(|list| (&*list.name, list.editable))
        .collect();
    assert_eq!(
        editable,
        [("Mine", true), ("Theirs", false), ("Smart", false)]
    );
    assert_eq!((list[1].track_count, &list[1].comment), (Some(1), &None));
    assert_eq!(&*list[1].artwork.as_ref().unwrap().remote_id, "al-al1");
    assert_eq!(list[2].updated_ms, None);
}

#[tokio::test]
async fn lyrics_come_in_order_and_at_the_right_time() {
    let server = Server::start(Kind::open()).await;
    let provider = server.provider();
    let lyrics = provider.features().lyrics.unwrap();
    let song = key(&provider, ItemKind::Track, "so0");
    let found = lyrics.lyrics(&song).await.unwrap();
    let lines = |at: usize| {
        let lines = found[at].lines.iter();
        lines
            .map(|line| (line.start_ms, line.text.as_str()))
            .collect::<Vec<_>>()
    };
    // The one without a word is left out.
    assert_eq!(found.len(), 2);
    assert_eq!((found[0].synced, &found[0].lang), (true, &None));
    assert_eq!(
        lines(0),
        [(Some(0), "First"), (Some(1900), "Second"), (Some(2900), "")]
    );
    // One line without a time leaves none that can be followed.
    assert_eq!(
        (found[1].synced, found[1].lang.as_deref()),
        (false, Some("de"))
    );
    assert_eq!(lines(1), [(None, "Erste"), (None, "Zweite")]);
    let none = key(&provider, ItemKind::Track, "so1");
    assert_eq!(lyrics.lyrics(&none).await.unwrap(), []);

    let plain = Server::start(Kind::plain()).await;
    let provider = plain.provider();
    let lyrics = provider.features().lyrics.unwrap();
    assert_eq!(lyrics.lyrics(&song).await.unwrap(), []);
    assert_eq!(plain.count("getLyricsBySongId"), 0);
}
