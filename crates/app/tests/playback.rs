//! Adding a folder of music and playing from the library.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/speaker.rs"]
mod speaker;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Bench, wait};
use rove_app::{
    AlbumOrder, Change, FolderScan, PcmMut, PlayFrom, Playback, RateChange, Repeat, Rove,
    TrackOrder, Verdict, ViewKind,
};
use rove_types::{ItemKey, ItemKind};
use speaker::{Speaker, hear};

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

fn until_songs_are(rove: &Rove, want: u32) {
    let start = Instant::now();
    while count(rove, ViewKind::Tracks(TrackOrder::Title)) != want {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "not {want} songs"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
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

/// A bench with the music read, one song of it a favourite, and that song.
fn with_a_favourite(music: &Path) -> (Bench, Arc<Rove>, ItemKey) {
    let bench = Bench::new();
    let rove = bench.open();
    rove.add_music_folder(music).unwrap();
    let source = rove.sources().unwrap()[0].id.clone();
    let song = ItemKey::new(source, ItemKind::Track, "Night Drive/01 one.flac");
    wait(rove.set_favourite(song.clone(), true)).unwrap();
    (bench, rove, song)
}

#[test]
fn a_file_that_cannot_be_read_for_a_moment_stays_a_favourite() {
    let folder = tempfile::tempdir().unwrap();
    let music = copy_of_the_music(folder.path());
    let (_bench, rove, song) = with_a_favourite(&music);
    let file = music.join("Night Drive/01 one.flac");
    let good = std::fs::read(&file).unwrap();
    std::fs::write(&file, b"half written").unwrap();
    std::fs::remove_file(music.join("Night Drive/02 two.flac")).unwrap();
    let found = rove.rescan_music_folders().unwrap();
    assert_eq!((found.tracks, found.unreadable), (1, 1));
    // What is really gone goes, and the album of what stays is still there.
    assert_eq!(count(&rove, ViewKind::Tracks(TrackOrder::Title)), 2);
    assert_eq!(count(&rove, ViewKind::Albums(AlbumOrder::Artist)), 1);
    assert_eq!(count(&rove, ViewKind::Artists), 1);
    assert!(rove.is_favourite(&song).unwrap());

    std::fs::write(&file, good).unwrap();
    rove.rescan_music_folders().unwrap();
    assert!(rove.is_favourite(&song).unwrap());

    std::fs::remove_file(&file).unwrap();
    rove.rescan_music_folders().unwrap();
    assert_eq!(count(&rove, ViewKind::Tracks(TrackOrder::Title)), 1);
    assert_eq!(count(&rove, ViewKind::Albums(AlbumOrder::Artist)), 0);
    rove.close().unwrap();
}

#[test]
fn an_empty_folder_where_there_was_music_keeps_what_is_known() {
    let folder = tempfile::tempdir().unwrap();
    let music = copy_of_the_music(folder.path());
    let (_bench, rove, song) = with_a_favourite(&music);
    // What is left of a drive that is not mounted.
    std::fs::remove_dir_all(&music).unwrap();
    std::fs::create_dir(&music).unwrap();
    assert!(rove.rescan_music_folders().is_err());
    assert_eq!(count(&rove, ViewKind::Tracks(TrackOrder::Title)), 3);
    assert!(rove.is_favourite(&song).unwrap());

    // A new folder may be empty.
    let empty = folder.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    assert_eq!(rove.add_music_folder(&empty).unwrap().tracks, 0);
    rove.close().unwrap();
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

#[test]
fn the_queue_and_the_place_in_it_outlast_the_session() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let music = copy_of_the_music(folder.path());
    let rove = bench.open();
    rove.add_music_folder(&music).unwrap();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    let from = PlayFrom::Songs {
        order: TrackOrder::Title,
        row: 1,
    };
    playback.play(from).unwrap();
    hear(&playback, &speaker, "Second Wind");
    let start = Instant::now();
    while playback.now_playing().unwrap().position_ms < 100 {
        assert!(start.elapsed() < Duration::from_secs(10), "no progress");
        hear(&playback, &speaker, "Second Wind");
        if let Some(render) = speaker.0.lock().unwrap().as_mut() {
            render.render(PcmMut::I32(&mut [0; 64]));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    playback.toggle_pause();
    while !playback.now_playing().unwrap().paused {
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(50));
    let left = playback.now_playing().unwrap().position_ms;
    playback.save_place().unwrap();
    drop(playback);
    rove.close().unwrap();
    drop(rove);

    // The first track goes away between the runs.
    std::fs::remove_file(music.join("Night Drive/01 one.flac")).unwrap();
    let rove = bench.open();
    rove.rescan_music_folders().unwrap();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    playback.restore().unwrap();
    let start = Instant::now();
    while playback.now_playing().is_none() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "nothing came back"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let now = playback.now_playing().unwrap();
    assert_eq!(
        (now.title.as_str(), now.paused, now.position_ms),
        ("Second Wind", true, left)
    );
    assert!(
        speaker.0.lock().unwrap().is_none(),
        "the device is not opened yet"
    );

    // Another track can be chosen while paused, and is shown before it is heard.
    playback.next();
    let start = Instant::now();
    while playback
        .now_playing()
        .is_none_or(|now| now.title != "untagged")
    {
        assert!(start.elapsed() < Duration::from_secs(10), "no untagged");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(playback.now_playing().unwrap().paused);
    playback.toggle_pause();
    hear(&playback, &speaker, "untagged");
    drop(playback);
    rove.close().unwrap();
}

#[test]
fn the_signal_path_the_device_and_the_volume_are_known_and_kept() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let rove = bench.open();
    rove.add_music_folder(&copy_of_the_music(folder.path()))
        .unwrap();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    assert!(playback.signal().is_none());
    assert_eq!(playback.output_device().unwrap(), None);
    let from = PlayFrom::Songs {
        order: TrackOrder::Title,
        row: 0,
    };
    playback.play(from).unwrap();
    hear(&playback, &speaker, "First Light");
    let signal = playback.signal().unwrap();
    assert_eq!(
        (
            signal.codec.as_str(),
            signal.bit_depth,
            signal.device.as_str()
        ),
        ("flac", Some(16), "Test speaker")
    );
    assert_eq!(signal.path.changes, []);
    assert_eq!(signal.path.verdict(), Verdict::LosslessOutputUnknown);

    playback.set_volume(0.5);
    let signal = playback.signal().unwrap();
    assert_eq!(signal.path.changes, [Change::Volume(0.5)]);
    assert_eq!(signal.path.verdict(), Verdict::LosslessAltered);

    playback
        .set_output_device(Some("other".to_owned()))
        .unwrap();
    assert_eq!(playback.rate_change(), RateChange::KeepStream);
    playback.set_rate_change(RateChange::MatchTrack);
    playback.store_rate_change().unwrap();
    playback.save_place().unwrap();
    drop(playback);
    rove.close().unwrap();
    drop(rove);
    let rove = bench.open();
    let playback = Playback::new(Arc::clone(&rove), Box::new(Speaker::default())).unwrap();
    assert_eq!(playback.output_device().unwrap().as_deref(), Some("other"));
    assert_eq!(playback.rate_change(), RateChange::MatchTrack);
    assert!((playback.volume() - 0.5).abs() < f32::EPSILON);
    drop(playback);
    rove.close().unwrap();
}

#[test]
fn repeat_goes_round_and_the_order_is_kept() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let music = copy_of_the_music(folder.path());
    let rove = bench.open();
    rove.add_music_folder(&music).unwrap();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    assert_eq!(playback.repeat(), Repeat::Off);
    assert!(!playback.shuffled());

    let order = TrackOrder::Title;
    playback.set_repeat(Repeat::All);
    playback.play(PlayFrom::Songs { order, row: 2 }).unwrap();
    hear(&playback, &speaker, "untagged");
    // Round to the first track, which only repeat makes possible.
    hear(&playback, &speaker, "First Light");

    playback.set_shuffled(true);
    playback.store_order().unwrap();
    drop(playback);
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    assert_eq!(playback.repeat(), Repeat::All);
    assert!(playback.shuffled());
    playback.set_shuffled(false);
    playback.set_repeat(Repeat::Off);
    playback.store_order().unwrap();
    drop(playback);
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker)).unwrap();
    assert_eq!(playback.repeat(), Repeat::Off);
    assert!(!playback.shuffled());
    drop(playback);
    rove.close().unwrap();
}

#[test]
fn a_watched_folder_is_read_when_it_changes() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let music = copy_of_the_music(folder.path());
    let rove = bench.open();
    rove.add_music_folder(&music).unwrap();
    let watch = rove_app::FolderWatch::new(Arc::clone(&rove));
    watch.refresh().unwrap();

    std::fs::copy(
        music.join("untagged.flac"),
        music.join("Night Drive/more.flac"),
    )
    .unwrap();
    until_songs_are(&rove, 4);
    std::fs::remove_file(music.join("untagged.flac")).unwrap();
    until_songs_are(&rove, 3);
    drop(watch);
    rove.close().unwrap();
}

#[test]
fn a_folder_that_was_away_is_watched_again() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let music = copy_of_the_music(folder.path());
    let rove = bench.open();
    rove.add_music_folder(&music).unwrap();
    let watch = rove_app::FolderWatch::new(Arc::clone(&rove));
    watch.refresh().unwrap();

    std::fs::remove_dir_all(&music).unwrap();
    // So that the old watch has told of it.
    std::thread::sleep(Duration::from_secs(3));
    copy_of_the_music(folder.path());
    watch.refresh().unwrap();
    std::fs::remove_file(music.join("untagged.flac")).unwrap();
    until_songs_are(&rove, 2);
    // Folders in it are watched too.
    std::fs::remove_file(music.join("Night Drive/02 two.flac")).unwrap();
    until_songs_are(&rove, 1);
    drop(watch);
    rove.close().unwrap();
}

/// A named pipe holds the first reading, which has already listed the files.
#[cfg(target_os = "linux")]
#[test]
fn an_older_reading_does_not_undo_a_newer_one() {
    use std::os::unix::fs::OpenOptionsExt;
    const O_NONBLOCK: i32 = 0o4000;

    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let music = copy_of_the_music(folder.path());
    let rove = bench.open();
    rove.add_music_folder(&music).unwrap();
    let pipe = music.join("0.flac");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());

    let first = rove.run_blocking(Rove::rescan_music_folders);
    let start = Instant::now();
    // Opening it works only once the reading has come to it.
    let held = loop {
        let mut options = std::fs::OpenOptions::new();
        match options.write(true).custom_flags(O_NONBLOCK).open(&pipe) {
            Ok(held) => break held,
            Err(_) => assert!(start.elapsed() < Duration::from_secs(20)),
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    std::fs::remove_file(&pipe).unwrap();
    std::fs::copy(music.join("untagged.flac"), music.join("new.flac")).unwrap();
    let second = rove.run_blocking(Rove::rescan_music_folders);
    std::thread::sleep(Duration::from_millis(500));
    drop(held);
    wait(first).unwrap();
    wait(second).unwrap();
    assert_eq!(count(&rove, ViewKind::Tracks(TrackOrder::Title)), 4);
    rove.close().unwrap();
}

/// The stored plays in order, each as text.
fn plays(bench: &Bench) -> Vec<String> {
    let db = rove_db::Database::open(&bench.folder.path().join("rove.db")).unwrap();
    let plays = db.read(|conn| {
        let mut query = conn.prepare(
            "SELECT format('%s|%s|%s|%s|%d|%d|%s|%d|%s', p.title, p.artist, p.album, p.remote_id,
               p.completed, p.skipped, p.context, p.started_ms, a.name)
             FROM play p LEFT JOIN artist a ON a.identity_id = p.artist_identity ORDER BY p.id",
        )?;
        let rows = query.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    });
    plays.unwrap()
}

#[test]
fn what_was_heard_goes_into_the_history() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let rove = bench.open();
    rove.add_music_folder(&copy_of_the_music(folder.path()))
        .unwrap();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    playback
        .play(PlayFrom::Albums {
            order: AlbumOrder::Artist,
            row: 0,
        })
        .unwrap();
    // The first track plays to its end. The second is skipped for a song from the list.
    hear(&playback, &speaker, "First Light");
    bench.clock.advance(Duration::from_secs(5));
    hear(&playback, &speaker, "Second Wind");
    bench.clock.advance(Duration::from_secs(5));
    playback
        .play(PlayFrom::Songs {
            order: TrackOrder::Title,
            row: 2,
        })
        .unwrap();
    hear(&playback, &speaker, "untagged");
    // Closing stores the track that is playing. It was not skipped.
    playback.close();
    playback.close();
    rove.close().unwrap();
    assert_eq!(
        plays(&bench),
        [
            "First Light|The Examples|Night Drive|Night Drive/01 one.flac|1|0|album|1000000|The Examples",
            "Second Wind|The Examples|Night Drive|Night Drive/02 two.flac|0|1|album|1005000|The Examples",
            "untagged|||untagged.flac|0|0|songs|1010000|",
        ]
    );
}

#[test]
fn a_restored_queue_keeps_its_origin_and_recording_can_be_turned_off() {
    let bench = Bench::new();
    let folder = tempfile::tempdir().unwrap();
    let rove = bench.open();
    rove.add_music_folder(&copy_of_the_music(folder.path()))
        .unwrap();
    let mut config = rove.config();
    config.history.record_plays = false;
    rove.set_config(config.clone()).unwrap();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    playback
        .play(PlayFrom::Albums {
            order: AlbumOrder::Artist,
            row: 0,
        })
        .unwrap();
    hear(&playback, &speaker, "First Light");
    drop(playback);
    config.history.record_plays = true;
    rove.set_config(config).unwrap();
    rove.close().unwrap();
    drop(rove);
    assert_eq!(plays(&bench), [""; 0]);

    let rove = bench.open();
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(&rove), Box::new(speaker.clone())).unwrap();
    playback.restore().unwrap();
    while playback.now_playing().is_none() {
        std::thread::sleep(Duration::from_millis(1));
    }
    playback.toggle_pause();
    let start = Instant::now();
    while playback.now_playing().unwrap().position_ms < 50 {
        assert!(start.elapsed() < Duration::from_secs(10), "no progress");
        hear(&playback, &speaker, "First Light");
        if let Some(render) = speaker.0.lock().unwrap().as_mut() {
            render.render(PcmMut::I32(&mut [0; 64]));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    drop(playback);
    rove.close().unwrap();
    let stored = plays(&bench);
    assert_eq!(stored.len(), 1);
    assert!(stored[0].contains("|0|0|album|"), "{stored:?}");
}
