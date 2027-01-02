//! Mixes that appear and change by themselves.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{Bench, PATIENCE, new_source, tracks};
use rove_app::{MixKind, MixRow, PageAnswer, Reason, Rove, ViewKind, ViewRows};
use rove_types::{Item, SourceId};

fn mixes(rove: &Rove) -> Vec<MixRow> {
    let view = rove.open_view(ViewKind::Mixes).unwrap();
    let answer = rove.page(view.id, view.version, 0, 50).unwrap();
    rove.close_view(view.id);
    match answer {
        PageAnswer::Page(page) => match page.rows {
            ViewRows::Mixes(rows) => rows,
            other => panic!("{other:?}"),
        },
        // It moved between the two calls.
        PageAnswer::Stale { .. } => mixes(rove),
    }
}

/// Waits for what the background task does.
fn eventually<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + PATIENCE;
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn store(rove: &Rove, source: &SourceId, genre: &str) {
    let mut items = tracks(source, 0..40);
    for item in &mut items {
        if let Item::Track(track) = item {
            track.genres = vec![genre.to_owned()];
        }
    }
    rove.store_items(source, items).unwrap();
}

#[test]
fn mixes_follow_the_library_by_themselves() {
    let bench = Bench::new();
    let rove: Arc<Rove> = bench.open();
    let source = rove.add_source(new_source(None)).unwrap();
    assert!(mixes(&rove).is_empty());
    store(&rove, &source, "Ambient");
    let mix = eventually("the first mix", || mixes(&rove).pop());
    assert!(matches!(mix.kind, MixKind::Genre(_)));
    assert_eq!((mix.subject.as_str(), mix.track_count), ("Ambient", 40));

    // It opens and explains itself like a playlist.
    let view = rove.open_view(ViewKind::PlaylistTracks(mix.id)).unwrap();
    assert_eq!(view.total, 40);
    let reasons = rove.mix_reasons(mix.id).unwrap();
    assert_eq!(reasons.len(), 40);
    assert_eq!(reasons[0], Some(Reason::SharesGenre("Ambient".to_owned())));
    assert!(rove.playlists_for(&source).unwrap().is_none());
    let playlists = rove.open_view(ViewKind::Playlists).unwrap();
    assert_eq!(playlists.total, 0, "a mix is no playlist of a server");

    store(&rove, &source, "Drone");
    eventually("the other genre", || {
        mixes(&rove).pop().filter(|mix| mix.subject == "Drone")
    });
    rove.close().unwrap();
}

#[test]
fn the_background_task_does_not_keep_the_session_open() {
    let bench = Bench::new();
    let rove = bench.open();
    let weak = Arc::downgrade(&rove);
    drop(rove);
    eventually("the session ends", || {
        weak.upgrade().is_none().then_some(())
    });
}
