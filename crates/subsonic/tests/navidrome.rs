//! The provider against a real server. `tools/navidrome/test.sh` starts one and runs this.
#![allow(clippy::unwrap_used)]

use std::env::var;

use rove_net::ClientConfig;
use rove_provider::{
    ByteStream, Cursor, ErrorKind, Playback, Provider, Quality, StreamRequest, StreamStart,
};
use rove_subsonic::{Login, SubsonicProvider};
use rove_testkit::contract::{self, Options};
use rove_types::{Item, ItemKey, Secret, SourceId, Track};

fn provider(password: &str) -> SubsonicProvider {
    let login = Login::Password {
        user: var("ROVE_NAVIDROME_USER").unwrap(),
        password: Secret::new(password.to_owned()),
    };
    let source = SourceId::new("home").unwrap();
    let mut http = ClientConfig::new("home");
    http.use_env_proxy = false;
    let url = var("ROVE_NAVIDROME_URL").expect("the address of a test server");
    SubsonicProvider::new(source, &url, login, http).unwrap()
}

async fn length(body: &mut dyn ByteStream) -> usize {
    let (mut length, mut buf) = (0, vec![0; 64 * 1024]);
    loop {
        match body.read(&mut buf).await.unwrap() {
            0 => return length,
            count => length += count,
        }
    }
}

async fn tracks(provider: &SubsonicProvider, mut cursor: Option<Cursor>, limit: u32) -> Vec<Track> {
    let mut tracks = Vec::new();
    loop {
        let batch = provider.catalogue().changes(cursor, limit).await.unwrap();
        tracks.extend(batch.items.into_iter().filter_map(|item| match item {
            Item::Track(track) => Some(*track),
            _ => None,
        }));
        if !batch.more {
            return tracks;
        }
        cursor = Some(batch.next);
    }
}

fn keys(tracks: &[Track]) -> Vec<&ItemKey> {
    let mut keys: Vec<_> = tracks.iter().map(|track| &track.key).collect();
    keys.sort_unstable();
    keys
}

#[tokio::test]
#[ignore = "needs a Navidrome server"]
async fn a_real_navidrome_keeps_the_contract() {
    let password = var("ROVE_NAVIDROME_PASSWORD").unwrap();
    let provider = provider(&password);
    let options = Options {
        canaries: vec![password, "127.0.0.1".to_owned()],
        ..Options::default()
    };
    let report = contract::check(&provider, &options).await;
    assert_eq!(report.violations, []);
    assert_eq!(report.skipped, []);

    let found = provider.probe().await.unwrap();
    assert!(found.server.unwrap().starts_with("navidrome"));

    // Page by page, in large pages, and from album to album as on a plain Subsonic server.
    let tracks = tracks(&provider, None, 500).await;
    let small = self::tracks(&provider, None, 2).await;
    let walk = Cursor("2:walk-artists:0::".to_owned());
    let walk = self::tracks(&provider, Some(walk), 20).await;
    assert!(tracks.len() >= 3);
    assert_eq!(keys(&tracks), keys(&small));
    assert_eq!(keys(&tracks), keys(&walk));
    let codec = |wanted: &str| {
        let mut tracks = tracks.iter();
        let found = tracks.find(|track| track.format.codec.as_deref() == Some(wanted));
        found.unwrap_or_else(|| panic!("the test library has {wanted}"))
    };
    let flac = codec("flac");
    assert!(flac.duration_ms > 0 && flac.added_ms.is_some());
    assert!(flac.format.sample_rate_hz.is_some() && !flac.title.is_empty());

    let Playback::Stream(source) = provider.playback() else {
        panic!("not a stream")
    };
    let request = |start| StreamRequest {
        start: StreamStart::TimeMs(start),
        quality: Quality::Transcode {
            codec: "mp3".into(),
            max_kbps: 320,
        },
    };
    // An MP3 is sent as it is, from its beginning, although a later start was asked for.
    let mp3 = codec("mp3");
    let mut body = source.open(&mp3.key, request(1000)).await.unwrap();
    assert!(!body.info().transcoded);
    assert_eq!(body.info().start, StreamStart::Byte(0));
    let whole = length(body.as_mut()).await;
    assert_eq!(Some(whole as u64), mp3.format.size_bytes);

    // Needs ffmpeg beside the server, as in the image of Navidrome.
    let mut body = source.open(&flac.key, request(1000)).await.unwrap();
    assert!(body.info().transcoded);
    assert_eq!(body.info().start, StreamStart::TimeMs(1000));
    assert!(length(body.as_mut()).await > 0);
}

#[tokio::test]
#[ignore = "needs a Navidrome server"]
async fn a_real_navidrome_refuses_a_wrong_password() {
    let error = provider("wrong").probe().await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::AuthRejected);
}
