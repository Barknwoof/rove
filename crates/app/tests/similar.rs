//! Similar and recommended artists through the application.

#![allow(clippy::unwrap_used)]

mod common;

use common::{Bench, new_source, wait};
use rove_app::{Basis, Reason, Rove, ViewKind, ViewRows};
use rove_types::{Artist, ArtistCredit, CreditRole, Item, ItemKey, ItemKind, RoveError, Track};

fn artists(rove: &Rove) -> Vec<rove_app::ArtistRow> {
    let view = rove.open_view(ViewKind::Artists).unwrap();
    let rove_app::PageAnswer::Page(page) = rove.page(view.id, view.version, 0, 10).unwrap() else {
        panic!("stale")
    };
    let ViewRows::Artists(rows) = page.rows else {
        panic!("not artists")
    };
    rows
}

#[test]
fn artists_are_recommended_from_favourites() {
    let bench = Bench::new();
    let rove = bench.open();
    let source = rove.add_source(new_source(None)).unwrap();
    let mut items = Vec::new();
    for name in ["Ada", "Bo"] {
        let key = ItemKey::new(source.clone(), ItemKind::Artist, name);
        items.push(Item::Artist(Box::new(Artist::new(key.clone(), name))));
        items.push(Item::Track(Box::new(Track {
            credits: vec![ArtistCredit {
                key: Some(key),
                name: name.to_owned(),
                role: CreditRole::Main,
            }],
            genres: vec!["Soul".to_owned()],
            ..Track::new(
                ItemKey::new(source.clone(), ItemKind::Track, name),
                name,
                name,
            )
        })));
    }
    // Artists go first.
    items.sort_by_key(|item| !matches!(item, Item::Artist(_)));
    rove.store_items(&source, items).unwrap();
    assert_eq!(rove.recommended_artists(5).unwrap().basis, Basis::Nothing);

    let rows = artists(&rove);
    wait(rove.set_favourite(rows[0].key.clone(), true)).unwrap();
    let found = rove.recommended_artists(5).unwrap();
    assert_eq!((found.basis, found.artists.len()), (Basis::Favourites, 1));
    let one = &found.artists[0];
    assert_eq!((&*one.artist.name, &*one.near.name), ("Bo", "Ada"));

    let close = rove.similar_artists(rows[1].id, 5).unwrap();
    assert_eq!(close.len(), 1);
    assert_eq!(close[0].artist.name, "Ada");
    let name = "Soul".to_owned();
    assert_eq!(close[0].reasons, [Reason::SharesGenre { name }]);
    assert!(rove.similar_artists(rows[1].id, 0).unwrap().is_empty());
    let unknown = rove.similar_artists(9_999, 5);
    assert!(matches!(unknown, Err(RoveError::NotFound { .. })));
    rove.close().unwrap();
}
