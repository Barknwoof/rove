//! Scanning a folder of real FLAC files with tags written by `flac`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use rove_types::{Item, SourceId};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/music")
}

#[test]
fn tags_become_artists_albums_and_tracks() {
    let source = SourceId::new("local1").unwrap();
    let scan = rove_local::scan(&source, &fixtures()).unwrap();
    assert_eq!(scan.unreadable, 1);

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
