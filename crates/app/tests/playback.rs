//! Adding a folder of music and playing from the library.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::Bench;
use rove_app::{
    AlbumOrder, FolderScan, OutputBackend, OutputError, OutputStream, PcmFormat, PcmMut, PlayFrom,
    Playback, Render, Rove, TrackOrder, ViewKind,
};

type Held = Arc<Mutex<Option<Box<dyn Render>>>>;

/// A device that plays when the test pulls.
#[derive(Clone, Default)]
struct Speaker(Held);

struct Stream;

impl OutputBackend for Speaker {
    fn preferred_rate(&self) -> Option<u32> {
        None
    }

    fn open(
        &mut self,
        _want: PcmFormat,
        render: Box<dyn Render>,
    ) -> Result<Box<dyn OutputStream>, OutputError> {
        *self.0.lock().unwrap() = Some(render);
        Ok(Box::new(Stream))
    }
}

impl OutputStream for Stream {
    fn set_running(&mut self, _running: bool) -> Result<(), OutputError> {
        Ok(())
    }

    fn lost(&self) -> bool {
        false
    }
}

fn copy_of_the_music(to: &Path) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../local/tests/music");
    let music = to.join("music");
    std::fs::create_dir_all(music.join("Night Drive")).unwrap();
    for file in [
        "Night Drive/01 one.flac",
        "Night Drive/02 two.flac",
        "untagged.flac",
    ] {
        std::fs::copy(from.join(file), music.join(file)).unwrap();
    }
    music
}

fn count(rove: &Rove, kind: ViewKind) -> u32 {
    let view = rove.open_view(kind).unwrap();
    rove.close_view(view.id);
    view.total
}

#[test]
fn a_folder_is_read_and_read_again() {
    let bench = Bench::new();
    let rove = bench.open();
    let folder = tempfile::tempdir().unwrap();
    let music = copy_of_the_music(folder.path());

    let found = rove.add_music_folder(&music).unwrap();
    assert_eq!(
        found,
        FolderScan {
            tracks: 3,
            unreadable: 0
        }
    );
    assert_eq!(count(&rove, ViewKind::Tracks(TrackOrder::Title)), 3);
    assert_eq!(count(&rove, ViewKind::Albums(AlbumOrder::Artist)), 1);
    assert_eq!(count(&rove, ViewKind::Artists), 1);

    std::fs::remove_dir_all(music.join("Night Drive")).unwrap();
    assert_eq!(rove.add_music_folder(&music).unwrap().tracks, 1);
    assert_eq!(rove.sources().unwrap().len(), 1);
    assert_eq!(count(&rove, ViewKind::Tracks(TrackOrder::Title)), 1);
    assert_eq!(count(&rove, ViewKind::Albums(AlbumOrder::Artist)), 0);

    assert!(
        rove.add_music_folder(&folder.path().join("nothing"))
            .is_err()
    );
    assert_eq!(rove.sources().unwrap().len(), 1);
    rove.close().unwrap();
}

/// Pulls until the track named is playing.
fn hear(playback: &Playback, speaker: &Speaker, title: &str) {
    let start = Instant::now();
    while playback.now_playing().is_none_or(|now| now.title != title) {
        assert!(start.elapsed() < Duration::from_secs(10), "no {title}");
        if let Some(render) = speaker.0.lock().unwrap().as_mut() {
            render.render(PcmMut::I32(&mut [0; 64]));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn an_album_and_the_song_list_can_be_played() {
    let bench = Bench::new();
    let rove = bench.open();
    let folder = tempfile::tempdir().unwrap();
    rove.add_music_folder(&copy_of_the_music(folder.path()))
        .unwrap();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    assert!(playback.now_playing().is_none());

    let from = PlayFrom::Albums {
        order: AlbumOrder::Artist,
        row: 0,
    };
    playback.play(from).unwrap();
    hear(&playback, &speaker, "First Light");
    let now = playback.now_playing().unwrap();
    assert_eq!(
        (now.artist.as_str(), now.duration_ms, now.paused),
        ("The Examples", 500, false)
    );
    playback.next();
    hear(&playback, &speaker, "Second Wind");

    // By title: "First Light", "Second Wind", "untagged". The row says where to start.
    let from = PlayFrom::Songs {
        order: TrackOrder::Title,
        row: 2,
    };
    playback.play(from).unwrap();
    hear(&playback, &speaker, "untagged");
    assert!(playback.problem().is_none());
    drop(playback);
    rove.close().unwrap();
}
