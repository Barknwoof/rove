//! Drawing songs by lot, and putting them in an order that is good to hear.

use std::collections::HashMap;
use std::hash::Hash;

/// One step of SplitMix64, which spreads the bits of any number.
fn scatter(value: u64) -> u64 {
    let mut z = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The lots of one mix on one day.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lots(u64);

impl Lots {
    pub(super) fn new(mix: &str, day: i64) -> Self {
        let text = mix
            .bytes()
            .fold(0, |sum, byte| scatter(sum ^ u64::from(byte)));
        Self(scatter(text ^ day.cast_unsigned()))
    }

    /// More than 0 and less than 1.
    fn of(self, identity: i64) -> f64 {
        let bits = scatter(self.0 ^ scatter(identity.cast_unsigned())) >> 12;
        (bits as f64 + 0.5) / (1_u64 << 52) as f64
    }

    /// Sorts so that the front is a weighted draw without putting back (Efraimidis and Spirakis). A song keeps its
    /// lot, so a change to one weight moves only that song. Weights of zero or less are left out.
    pub(super) fn draw<T>(
        self,
        items: impl IntoIterator<Item = T>,
        identity: impl Fn(&T) -> i64,
        weight: impl Fn(&T) -> f64,
    ) -> Vec<T> {
        let mut drawn: Vec<(f64, T)> = items
            .into_iter()
            .filter_map(|item| {
                let weight = weight(&item);
                (weight > 0.0).then(|| (-self.of(identity(&item)).ln() / weight, item))
            })
            .collect();
        drawn.sort_by(|a, b| a.0.total_cmp(&b.0));
        drawn.into_iter().map(|(_, item)| item).collect()
    }
}

/// Takes `want` items from the front, at most `cap` with the same key. If that gives fewer than `least`, the cap is
/// raised until it is enough, because a library can have few artists.
/// Items without a key are not counted.
pub(super) fn take<T: Clone, K: Hash + Eq>(
    items: &[T],
    key: impl Fn(&T) -> Option<K>,
    mut cap: usize,
    least: usize,
    want: usize,
) -> Vec<T> {
    loop {
        let mut counts: HashMap<K, usize> = HashMap::new();
        let allowed = items.iter().filter(|item| {
            let Some(key) = key(item) else {
                return true;
            };
            let count = counts.entry(key).or_default();
            *count += 1;
            *count <= cap
        });
        let taken: Vec<T> = allowed.take(want).cloned().collect();
        if taken.len() >= least.min(items.len()) || cap >= items.len() {
            return taken;
        }
        cap = cap.saturating_mul(2).max(1);
    }
}

/// Moves items so that two with the same key are not neighbours, as far as possible. Otherwise the order stays.
pub(super) fn spread<T, K: Eq + Hash>(items: Vec<T>, key: impl Fn(&T) -> K) -> Vec<T> {
    let mut left: HashMap<K, usize> = HashMap::new();
    for item in &items {
        *left.entry(key(item)).or_default() += 1;
    }
    let mut waiting = items;
    let mut done: Vec<T> = Vec::with_capacity(waiting.len());
    while !waiting.is_empty() {
        let last = done.last().map(&key);
        let count = |item: &T| left.get(&key(item)).copied().unwrap_or(0);
        // Someone with more than half of what is left must come now, or neighbours are certain later.
        let most = waiting
            .iter()
            .position(|item| count(item) * 2 > waiting.len() && last != Some(key(item)));
        let other = || waiting.iter().position(|item| last != Some(key(item)));
        let next = waiting.remove(most.or_else(other).unwrap_or(0));
        if let Some(count) = left.get_mut(&key(&next)) {
            *count -= 1;
        }
        done.push(next);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draw_holds_still_and_a_new_day_brings_another() {
        let draw = |day, heavy: f64| {
            Lots::new("x", day).draw(0..200_i64, |n| *n, |n| if *n == 7 { heavy } else { 1.0 })
        };
        assert_eq!(draw(1, 1.0), draw(1, 1.0));
        assert_ne!(draw(1, 1.0), draw(2, 1.0));
        let without = |mut list: Vec<i64>| {
            list.retain(|n| *n != 7);
            list
        };
        assert_eq!(without(draw(1, 1.0)), without(draw(1, 50.0)));
        assert!(!draw(1, 0.0).contains(&7));
    }

    #[test]
    fn heavier_songs_come_first_more_often() {
        let firsts = (0..1_000)
            .filter(|day| {
                let weight = |n: &i64| if *n == 0 { 9.0 } else { 1.0 };
                Lots::new("x", *day).draw(0..2_i64, |n| *n, weight)[0] == 0
            })
            .count();
        assert!(
            (860..=940).contains(&firsts),
            "{firsts} of 1000, not near 900"
        );
    }

    #[test]
    fn the_cap_gives_way_only_when_there_is_too_little() {
        let items = [1, 1, 1, 2, 2, 3];
        assert_eq!(take(&items, |n| Some(*n), 1, 3, 9), [1, 2, 3]);
        assert_eq!(take(&items, |n| Some(*n), 1, 5, 9), [1, 1, 2, 2, 3]);
        assert_eq!(take(&items, |n| Some(*n), 1, 50, 9), items);
        assert_eq!(take(&items, |n| Some(*n), 5, 1, 2), [1, 1]);
        assert_eq!(take(&items, |_| None::<u8>, 1, 1, 9), items);
    }

    #[test]
    fn no_neighbours_are_alike_when_that_is_possible() {
        // Every sequence of seven items with three keys.
        for code in 0..3_u32.pow(7) {
            let items: Vec<u32> = (0..7).map(|at| code / 3_u32.pow(at) % 3).collect();
            let most = (0..3)
                .map(|k| items.iter().filter(|n| **n == k).count())
                .max();
            let spread = spread(items.clone(), |n| *n);
            let (mut a, mut b) = (items.clone(), spread.clone());
            a.sort_unstable();
            b.sort_unstable();
            assert_eq!(a, b, "the same items");
            if most <= Some(4) {
                assert!(
                    spread.windows(2).all(|two| two[0] != two[1]),
                    "{items:?} {spread:?}"
                );
            }
        }
    }
}
