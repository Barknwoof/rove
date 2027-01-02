//! Paged views while the library changes.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::{AtomicBool, Ordering};

use common::{Bench, new_source, track, tracks};
use rove_app::{AlbumOrder, PageAnswer, Rove, TrackOrder, ViewId, ViewKind, ViewPage, ViewRows};
use rove_types::{Album, AlbumRef, Artist, Item, ItemKey, ItemKind, RoveError, SourceId};

const BY_TITLE: ViewKind = ViewKind::Tracks(TrackOrder::Title);

fn read(rove: &Rove, view: ViewId, version: u64, offset: u32, limit: u32) -> ViewPage {
    match rove.page(view, version, offset, limit).unwrap() {
        PageAnswer::Page(page) => page,
        PageAnswer::Stale { version } => panic!("stale, now {version}"),
    }
}

fn titles(page: ViewPage) -> Vec<String> {
    match page.rows {
        ViewRows::Tracks(rows) => rows.into_iter().map(|row| row.title).collect(),
        ViewRows::Albums(rows) => rows.into_iter().map(|row| row.title).collect(),
        ViewRows::Artists(rows) => rows.into_iter().map(|row| row.name).collect(),
        ViewRows::Playlists(rows) => rows.into_iter().map(|row| row.name).collect(),
        ViewRows::Mixes(rows) => rows.into_iter().map(|row| row.subject).collect(),
    }
}

fn setup(count: u32) -> (Bench, std::sync::Arc<Rove>, SourceId) {
    let bench = Bench::new();
    let rove = bench.open();
    let source = rove.add_source(new_source(None)).unwrap();
    rove.store_items(&source, tracks(&source, 0..count))
        .unwrap();
    (bench, rove, source)
}

#[test]
fn pages_cover_the_list_once_and_go_stale_after_a_change() {
    let (_bench, rove, source) = setup(450);
    let view = rove.open_view(BY_TITLE).unwrap();
    assert_eq!(view.total, 450);
    let mut all = Vec::new();
    for offset in [0, 200, 400, 600] {
        all.extend(titles(read(&rove, view.id, view.version, offset, 200)));
    }
    let expected: Vec<_> = (0..450).map(|n| format!("Track {n:06}")).collect();
    assert_eq!(all, expected);

    rove.store_items(&source, vec![track(&source, 450)])
        .unwrap();
    let PageAnswer::Stale { version } = rove.page(view.id, view.version, 0, 200).unwrap() else {
        panic!("the page should be stale");
    };
    assert!(version > view.version);
    assert_eq!(read(&rove, view.id, version, 400, 200).total, 451);
}

#[test]
fn a_change_moves_only_the_views_that_show_it() {
    let (_bench, rove, source) = setup(1);
    let artist_key = ItemKey::new(source.clone(), ItemKind::Artist, "a");
    let artist = |name: &str| Item::Artist(Box::new(Artist::new(artist_key.clone(), name)));
    let album_key = ItemKey::new(source.clone(), ItemKind::Album, "b");
    let album = |title: &str| Item::Album(Box::new(Album::new(album_key.clone(), title, "Band")));
    let Item::Track(mut song) = track(&source, 0) else {
        unreachable!()
    };
    song.album = Some(AlbumRef {
        key: album_key.clone(),
        title: "Old".to_owned(),
    });
    let items = vec![artist("Band"), album("Old"), Item::Track(song)];
    rove.store_items(&source, items).unwrap();

    let songs = rove.open_view(BY_TITLE).unwrap();
    let albums = rove.open_view(ViewKind::Albums(AlbumOrder::Title)).unwrap();
    let artists = rove.open_view(ViewKind::Artists).unwrap();
    let is_stale = |view: rove_app::ViewInfo| {
        matches!(
            rove.page(view.id, view.version, 0, 1).unwrap(),
            PageAnswer::Stale { .. }
        )
    };

    rove.store_items(&source, vec![artist("New Band")]).unwrap();
    assert_eq!([songs, albums, artists].map(is_stale), [false, false, true]);

    // A track row shows the title of its album.
    rove.store_items(&source, vec![album("New")]).unwrap();
    assert_eq!([songs, albums].map(is_stale), [true, true]);
    let version = rove.open_view(BY_TITLE).unwrap().version;
    let ViewRows::Tracks(rows) = read(&rove, songs.id, version, 0, 1).rows else {
        panic!("not tracks");
    };
    assert_eq!(rows[0].album_title.as_deref(), Some("New"));

    // Removing the source empties every list. Adding an empty one changes none.
    rove.remove_source(&source).unwrap();
    let songs = rove.open_view(BY_TITLE).unwrap();
    assert_eq!(songs.total, 0);
    rove.add_source(new_source(None)).unwrap();
    assert!(!is_stale(songs));
}

#[test]
fn wrong_requests_are_refused() {
    let (_bench, rove, _source) = setup(1);
    let view = rove.open_view(BY_TITLE).unwrap();
    for limit in [0, 201] {
        assert_eq!(
            rove.page(view.id, view.version, 0, limit),
            Err(RoveError::InvalidInput { what: "page limit" })
        );
    }
    rove.close_view(view.id);
    assert_eq!(
        rove.page(view.id, view.version, 0, 1),
        Err(RoveError::NotFound { what: "view" })
    );
}

/// Every write replaces all titles at once. A page that mixed two states, or that carried the wrong
/// version, would show another number than its version stands for.
#[test]
fn a_page_matches_its_version_while_another_thread_writes() {
    let (_bench, rove, source) = setup(20);
    let view = rove.open_view(BY_TITLE).unwrap();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for round in 1..=100 {
                let mut items = tracks(&source, 0..20);
                for item in &mut items {
                    if let Item::Track(track) = item {
                        track.title = format!("{}", view.version + round);
                    }
                }
                rove.store_items(&source, items).unwrap();
            }
            done.store(true, Ordering::SeqCst);
        });
        let (mut version, mut seen) = (view.version, 0);
        while !done.load(Ordering::SeqCst) {
            match rove.page(view.id, version, 0, 200).unwrap() {
                PageAnswer::Stale { version: now } => version = now,
                PageAnswer::Page(page) if version > view.version => {
                    seen += 1;
                    let titles = titles(page);
                    assert_eq!(titles, vec![version.to_string(); 20]);
                }
                PageAnswer::Page(_) => {}
            }
        }
        assert!(seen > 0, "the reader never met a changed list");
    });
}
