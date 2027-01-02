//! Reading and changing the play queue, and being told when something changed.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/speaker.rs"]
mod speaker;

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use common::Bench;
use rove_app::{PlayFrom, Playback, QueuePage, Repeat, Rove, TrackOrder};
use speaker::{Speaker, hear};

const SONGS: PlayFrom = PlayFrom::Songs {
    order: TrackOrder::Title,
    row: 0,
};

fn start(rove: &Arc<Rove>) -> (Playback, Speaker) {
    let speaker = Speaker::default();
    let playback = Playback::new(Arc::clone(rove), Box::new(speaker.clone())).unwrap();
    (playback, speaker)
}

fn library(bench: &Bench) -> Arc<Rove> {
    let rove = bench.open();
    let music = Path::new(env!("CARGO_MANIFEST_DIR")).join("../local/tests/music");
    rove.add_music_folder(&music.canonicalize().unwrap())
        .unwrap();
    rove
}

fn titles(page: &QueuePage) -> Vec<String> {
    page.rows.iter().map(|row| row.title.clone()).collect()
}

fn until(playback: &Playback, what: impl Fn(&QueuePage) -> bool) -> QueuePage {
    let start = Instant::now();
    loop {
        let page = playback.queue(0, 200);
        if what(&page) {
            return page;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "{page:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn the_queue_is_read_changed_and_kept() {
    let bench = Bench::new();
    let rove = library(&bench);
    let (playback, speaker) = start(&rove);
    assert_eq!(playback.queue(0, 10).current, None);
    playback.play(SONGS).unwrap();
    let page = until(&playback, |page| page.current == Some(0));
    let all = titles(&page);
    assert!(all.len() >= 3);
    let slice = playback.queue(1, 1);
    assert_eq!(titles(&slice), all[1..2]);
    assert_eq!((slice.total as usize, slice.offset), (all.len(), 1));
    hear(&playback, &speaker, &all[0]);

    // The last one comes next, the one after it goes, and the same songs are added once more at the end.
    let last = page.rows.last().unwrap().entry;
    playback.move_in_queue(last, 1);
    playback.remove_from_queue(page.rows[1].entry);
    playback.play_last(SONGS).unwrap();
    let mut expected = all.clone();
    let moved = expected.pop().unwrap();
    expected[1] = moved;
    expected.extend(all.clone());
    let page = until(&playback, |page| page.total as usize == expected.len());
    assert_eq!(titles(&page), expected);
    assert!(page.revision > slice.revision);

    playback.jump_to(page.rows[1].entry);
    hear(&playback, &speaker, &expected[1]);
    playback.save_place().unwrap();
    drop(playback);
    let (playback, _) = start(&rove);
    playback.restore().unwrap();
    let page = until(&playback, |page| page.total > 0 && page.current.is_some());
    assert_eq!((titles(&page), page.current), (expected, Some(1)));

    playback.clear_upcoming();
    until(&playback, |page| page.total == 2);
    playback.play_next(SONGS).unwrap();
    let page = until(&playback, |page| page.total as usize == 2 + all.len());
    assert_eq!(titles(&page)[2..], all);
    drop(playback);
    rove.close().unwrap();
}

#[test]
fn a_client_is_told_and_playback_starts_again_after_the_end() {
    let bench = Bench::new();
    let rove = library(&bench);
    let (playback, speaker) = start(&rove);
    let (sender, told) = channel();
    playback.set_listener(Some(Arc::new(move || {
        let _ = sender.send(());
    })));
    playback.set_repeat(Repeat::Off);
    told.recv_timeout(Duration::from_secs(10)).unwrap();
    // With nothing to add to, it plays.
    playback.play_next(SONGS).unwrap();
    told.recv_timeout(Duration::from_secs(10)).unwrap();
    let first = until(&playback, |page| page.current.is_some());
    let first = first.rows[0].title.clone();
    hear(&playback, &speaker, &first);
    playback.clear_upcoming();
    until(&playback, |page| page.total == 1);

    let start = Instant::now();
    while playback.queue(0, 1).current.is_some() {
        assert!(start.elapsed() < Duration::from_secs(20), "no end");
        if let Some(render) = speaker.0.lock().unwrap().as_mut() {
            render.render(rove_app::PcmMut::I32(&mut [0; 4096]));
        }
    }
    assert!(playback.now_playing().is_none());
    playback.toggle_pause();
    hear(&playback, &speaker, &first);
    assert!(!playback.now_playing().unwrap().paused);
    drop(playback);
    rove.close().unwrap();
}
