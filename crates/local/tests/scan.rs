//! Scanning a folder of real FLAC files with tags written by `flac`.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use rove_types::{Item, SourceId};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/music")
}

#[test]
fn tags_become_artists_albums_and_tracks() {
    let source = SourceId::new("local1").unwrap();
    let scan = rove_local::scan(&source, &fixtures()).unwrap();
    assert_eq!(scan.unreadable, 1);
    assert_eq!(scan.unread, ["broken.flac"]);

    let mut names = Vec::new();
    let mut tracks = Vec::new();
    for item in &scan.items {
        match item {
            Item::Artist(artist) => names.push(artist.name.clone()),
            Item::Album(album) => {
                assert_eq!(
                    (album.title.as_str(), album.year),
                    ("Night Drive", Some(2021))
                );
                assert_eq!(album.artist_text, "The Examples");
            }
            Item::Track(track) => tracks.push(track),
        }
    }
    assert_eq!(names, ["The Examples"]);
    assert_eq!(tracks.len(), 3);

    let first = tracks[0];
    assert_eq!(first.key.remote_id.as_ref(), "Night Drive/01 one.flac");
    assert_eq!(
        (first.title.as_str(), first.number),
        ("First Light", Some(1))
    );
    assert_eq!(first.artist_text, "The Examples");
    assert_eq!(first.album.as_ref().unwrap().title, "Night Drive");
    assert_eq!(first.duration_ms, 500);
    assert_eq!(first.format.sample_rate_hz, Some(8000));

    // Without tags the file name is the title.
    let untagged = tracks[2];
    assert_eq!(untagged.title, "untagged");
    assert!(untagged.album.is_none() && untagged.artist_text.is_empty());
}

#[test]
fn a_missing_folder_is_an_error() {
    let source = SourceId::new("local1").unwrap();
    assert!(rove_local::scan(&source, &fixtures().join("nothing")).is_err());
}

#[test]
fn every_format_is_found_with_its_tags() {
    let music = Path::new(env!("CARGO_MANIFEST_DIR")).join("../audio/tests/fixtures/formats");
    let source = SourceId::new("local1").unwrap();
    let scan = rove_local::scan(&source, &music).unwrap();
    assert_eq!(scan.unreadable, 0);
    let mut found: Vec<_> = scan
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Track(track) => Some((
                track.path.clone().unwrap(),
                track.format.codec.clone().unwrap(),
                track.title.clone(),
                track.number,
            )),
            _ => None,
        })
        .collect();
    found.sort();
    let tagged = |file: &str, codec: &str| {
        let title = "First Light".to_owned();
        (file.to_owned(), codec.to_owned(), title, Some(1))
    };
    // A file without tags is named after itself.
    let bare =
        |file: &str, title: &str| (file.to_owned(), "pcm".to_owned(), title.to_owned(), None);
    let expected = [
        tagged("alac.m4a", "alac"),
        bare("tone-24.wav", "tone-24"),
        bare("tone-opus-ref.wav", "tone-opus-ref"),
        tagged("tone.m4a", "aac"),
        tagged("tone.mp3", "mp3"),
        tagged("tone.ogg", "vorbis"),
        tagged("tone.opus", "opus"),
    ];
    // tone.wav sorts last. Its tags have a test of their own.
    assert_eq!(found.len(), 8);
    assert_eq!(found[..7], expected);
    assert_eq!(found[7].0, "tone.wav");
    assert_eq!(found[7].1, "pcm");
}

#[test]
fn a_wav_file_has_its_tags_and_an_alac_file_its_depth() {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../audio/tests/fixtures/formats");
    let music = tempfile::tempdir().unwrap();
    std::fs::copy(samples.join("alac.m4a"), music.path().join("1.m4a")).unwrap();
    // The tags after the sound, where many programs put them.
    let mut wav = std::fs::read(samples.join("tone-24.wav")).unwrap();
    let tags =
        b"INFOINAM\x06\0\0\0Dusk\0\0IART\x04\0\0\0Ada\0IPRD\x06\0\0\0Night\0ITRK\x02\0\0\x007\0";
    wav.extend_from_slice(b"LIST");
    wav.extend_from_slice(&u32::try_from(tags.len()).unwrap().to_le_bytes());
    wav.extend_from_slice(tags);
    std::fs::write(music.path().join("2.wav"), wav).unwrap();

    let source = SourceId::new("local1").unwrap();
    let scan = rove_local::scan(&source, music.path()).unwrap();
    let mut tracks: Vec<_> = scan
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Track(track) => Some(track),
            _ => None,
        })
        .collect();
    tracks.sort_by_key(|track| track.path.clone());
    assert_eq!(tracks[0].format.bit_depth, Some(16));
    let wav = tracks[1];
    assert_eq!((wav.title.as_str(), wav.number), ("Dusk", Some(7)));
    assert_eq!(wav.artist_text, "Ada");
    assert_eq!(wav.album.as_ref().unwrap().title, "Night");
    assert_eq!(wav.format.bit_depth, Some(24));
}
