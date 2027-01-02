//! Queue order with repeat and shuffle.

#![allow(clippy::unwrap_used)]

use rove_audio::{Queue, Repeat};

fn queue(length: u32, start: usize) -> Queue<u32> {
    let mut queue = Queue::default();
    queue.replace(0..length, start);
    queue
}

fn items(queue: &Queue<u32>) -> Vec<u32> {
    queue.playing_order().map(|entry| entry.item).collect()
}

fn now(queue: &Queue<u32>) -> Option<u32> {
    queue.current().map(|entry| entry.item)
}

#[test]
fn a_queue_ends_or_repeats() {
    let mut ends = queue(2, 0);
    assert_eq!(ends.upcoming().unwrap().item, 1);
    assert_eq!(ends.advance().unwrap().item, 1);
    assert!(ends.upcoming().is_none() && ends.advance().is_none());
    assert_eq!(now(&ends), Some(1));
    assert!(ends.skip_forward().is_none());

    ends.set_repeat(Repeat::All);
    assert_eq!(ends.advance().unwrap().item, 0);
    assert_eq!(ends.skip_back().unwrap().item, 1);

    ends.set_repeat(Repeat::One);
    assert_eq!(ends.upcoming().unwrap().item, 1);
    assert_eq!(ends.advance().unwrap().item, 1);
    assert_eq!(ends.skip_forward().unwrap().item, 0);
}

#[test]
fn skipping_back_at_the_start_stays_without_repeat() {
    let mut start = queue(3, 0);
    assert_eq!(start.skip_back().unwrap().item, 0);
}

#[test]
fn shuffle_keeps_the_current_track_and_can_be_undone() {
    let mut shuffled = queue(20, 7);
    shuffled.set_shuffle(Some(42));
    assert_eq!(now(&shuffled), Some(7));
    let order = items(&shuffled);
    assert_eq!(order[0], 7);
    assert_ne!(order, (0..20).collect::<Vec<_>>());
    let mut sorted = order.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..20).collect::<Vec<_>>());

    // The seed alone decides the order, so it can be restored after a restart.
    let mut again = queue(20, 7);
    again.set_shuffle(Some(42));
    assert_eq!(items(&again), order);

    shuffled.advance();
    let playing = now(&shuffled);
    shuffled.set_shuffle(None);
    assert_eq!(items(&shuffled), (0..20).collect::<Vec<_>>());
    assert_eq!(now(&shuffled), playing);
}

#[test]
fn adding_goes_next_or_last() {
    let mut adding = queue(3, 1);
    adding.add_next([10, 11]);
    adding.add_last([12]);
    assert_eq!(items(&adding), [0, 1, 10, 11, 2, 12]);
    assert_eq!(now(&adding), Some(1));

    let mut empty = Queue::default();
    empty.add_next([5]);
    assert_eq!(now(&empty), Some(5));

    // While shuffled, "next" still means next.
    let mut shuffled = queue(10, 4);
    shuffled.set_shuffle(Some(1));
    shuffled.add_next([99]);
    assert_eq!(shuffled.upcoming().unwrap().item, 99);
    shuffled.set_shuffle(None);
    assert_eq!(items(&shuffled), [0, 1, 2, 3, 4, 99, 5, 6, 7, 8, 9]);
}

#[test]
fn removing_keeps_the_right_track_current() {
    let mut removing = queue(3, 1);
    let ids: Vec<_> = removing.playing_order().map(|entry| entry.id).collect();
    assert!(removing.remove(ids[0]));
    assert_eq!(now(&removing), Some(1));
    // The current one: the next takes over.
    assert!(removing.remove(ids[1]));
    assert_eq!(now(&removing), Some(2));
    assert!(removing.remove(ids[2]));
    assert!(removing.is_empty() && now(&removing).is_none());
    assert!(!removing.remove(ids[2]));
}

#[test]
fn the_same_track_can_be_queued_twice() {
    let mut twice = Queue::default();
    twice.replace([1, 1], 0);
    let ids: Vec<_> = twice.playing_order().map(|entry| entry.id).collect();
    assert_ne!(ids[0], ids[1]);
    assert!(twice.jump(ids[1]));
    assert_eq!(twice.current().unwrap().id, ids[1]);
}

fn order(queue: &Queue<char>) -> String {
    queue.playing_order().map(|entry| entry.item).collect()
}

#[test]
fn entries_move_and_the_rest_can_be_cleared() {
    let mut queue = Queue::default();
    queue.replace("abcde".chars(), 1);
    let id = |queue: &Queue<char>, item| {
        let mut found = queue.playing_order().filter(|entry| entry.item == item);
        found.next().unwrap().id
    };
    let before = queue.revision();
    assert!(queue.move_to(id(&queue, 'e'), 0));
    assert_eq!(
        (order(&queue).as_str(), queue.current_place()),
        ("eabcd", Some(2))
    );
    assert!(queue.move_to(id(&queue, 'b'), 99));
    assert_eq!(
        (order(&queue).as_str(), queue.current_place()),
        ("eacdb", Some(4))
    );
    assert!(queue.revision() > before);
    assert!(!queue.move_to(99, 0));

    // While shuffled, only the playing order changes.
    queue.set_shuffle(Some(7));
    let last = queue.playing_order().last().unwrap().id;
    assert!(queue.move_to(last, 1));
    assert_eq!(queue.order()[1], last);
    queue.set_shuffle(None);
    assert_eq!(order(&queue), "eacdb");

    queue.jump(id(&queue, 'a'));
    queue.clear_upcoming();
    assert_eq!((order(&queue).as_str(), queue.entries().len()), ("ea", 2));
    let before = queue.revision();
    queue.clear_upcoming();
    assert_eq!(queue.revision(), before);
}
