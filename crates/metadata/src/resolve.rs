//! Deciding which release of a search is the album in the library.
//!
//! A wrong match puts a wrong year and cover on an album, and a missed one only leaves it as it was. So when in doubt
//! there is no match.

use crate::names::{key, without_edition};

/// What the library knows about an album.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub title: String,
    pub artist: String,
    /// How many of its tracks are in the library. It may be only a part.
    pub tracks: u32,
    pub year: Option<i32>,
}

/// A release that the search found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub release: String,
    /// All editions of an album are one group. The year, the genres and the type belong to it.
    pub group: String,
    pub title: String,
    pub artist: String,
    pub tracks: Option<u32>,
    pub year: Option<i32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Match {
        release: String,
        confidence: f64,
    },
    /// Something fits, but not well enough, or two albums fit alike.
    Unsure,
    Nothing,
}

const ENOUGH: f64 = 0.8;
/// How much better the best must be than any other album.
const LEAD: f64 = 0.07;

/// Names that tags use when there is none.
const NO_NAME: [&str; 7] = [
    "",
    "unknown",
    "unknown album",
    "unknown artist",
    "untitled",
    "no album",
    "no artist",
];

/// Whether it makes sense to search for it.
pub fn has_names(wanted: &Wanted) -> bool {
    [&wanted.title, &wanted.artist]
        .iter()
        .all(|name| !NO_NAME.contains(&key(name).as_str()))
}

pub fn choose(wanted: &Wanted, found: &[Candidate]) -> Verdict {
    let mut scored: Vec<(f64, &Candidate)> = found
        .iter()
        .filter_map(|candidate| Some((score(wanted, candidate)?, candidate)))
        .collect();
    // Stable, so that the order of the search decides between equals.
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let Some(&(confidence, best)) = scored.first() else {
        return Verdict::Nothing;
    };
    let other = scored.iter().find(|(_, other)| other.group != best.group);
    if confidence < ENOUGH || other.is_some_and(|(score, _)| confidence - score < LEAD) {
        return Verdict::Unsure;
    }
    Verdict::Match {
        release: best.release.clone(),
        confidence,
    }
}

/// From 0 to 1. `None` if it is another album for sure.
fn score(wanted: &Wanted, found: &Candidate) -> Option<f64> {
    let title = if key(&wanted.title) == key(&found.title) {
        1.0
    } else if key(without_edition(&wanted.title)) == key(without_edition(&found.title)) {
        0.9
    } else {
        return None;
    };
    let artist = same_artist(&key(&wanted.artist), &key(&found.artist))?;
    let tracks = match found.tracks {
        Some(tracks) if tracks == wanted.tracks => 1.0,
        Some(tracks) if tracks > wanted.tracks => 0.6,
        Some(_) => 0.3,
        None => 0.5,
    };
    let year = match (wanted.year, found.year) {
        (Some(a), Some(b)) => match a.abs_diff(b) {
            0 => 1.0,
            1 => 0.8,
            _ => 0.2,
        },
        _ => 0.5,
    };
    Some(0.35 * title + 0.35 * artist + 0.2 * tracks + 0.1 * year)
}

pub(crate) fn same_artist(a: &str, b: &str) -> Option<f64> {
    let various = |name: &str| matches!(name, "various" | "various artists" | "va");
    if a == b || (various(a) && various(b)) {
        return Some(1.0);
    }
    // "Queen" and "Queen and David Bowie".
    let holds = |long: &str, short: &str| {
        !short.is_empty() && format!(" {long} ").contains(&format!(" {short} "))
    };
    (holds(a, b) || holds(b, a)).then_some(0.7)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(title: &str, artist: &str, tracks: u32, year: Option<i32>) -> Wanted {
        Wanted {
            title: title.to_owned(),
            artist: artist.to_owned(),
            tracks,
            year,
        }
    }

    fn found(id: &str, title: &str, artist: &str, tracks: u32, year: i32) -> Candidate {
        let (group, _) = id.split_once('-').unwrap();
        Candidate {
            release: id.to_owned(),
            group: group.to_owned(),
            title: title.to_owned(),
            artist: artist.to_owned(),
            tracks: Some(tracks),
            year: Some(year),
        }
    }

    fn release(verdict: Verdict) -> String {
        match verdict {
            Verdict::Match { release, .. } => release,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn editions_of_one_album_do_not_compete() {
        let all = [
            found("a-1", "OK Computer", "Radiohead", 12, 1997),
            found("a-2", "OK Computer", "Radiohead", 23, 2017),
            found("b-1", "OK Computer Tribute", "Others", 12, 1997),
        ];
        let wanted = wanted("OK Computer (Deluxe Edition)", "Radiohead", 23, Some(2017));
        assert_eq!(release(choose(&wanted, &all)), "a-2");
    }

    #[test]
    fn the_album_wins_over_its_single() {
        let all = [
            found("s-1", "Hello", "Adele", 1, 2015),
            found("a-1", "Hello", "Adele", 11, 2015),
        ];
        let wanted = wanted("Hello", "Adele", 11, None);
        assert_eq!(release(choose(&wanted, &all)), "a-1");
    }

    #[test]
    fn two_albums_of_one_name_need_a_year() {
        let all = [
            found("a-1", "Weezer", "Weezer", 10, 1994),
            found("b-1", "Weezer", "Weezer", 10, 2001),
        ];
        let without = wanted("Weezer", "Weezer", 10, None);
        assert_eq!(choose(&without, &all), Verdict::Unsure);
        let with = wanted("Weezer", "Weezer", 10, Some(2001));
        assert_eq!(release(choose(&with, &all)), "b-1");
    }

    #[test]
    fn another_artist_or_title_never_matches() {
        let all = [found("a-1", "Greatest Hits", "Queen", 17, 1981)];
        for (title, artist) in [("Greatest Hits", "ABBA"), ("Greatest Hits II", "Queen")] {
            let wanted = wanted(title, artist, 17, Some(1981));
            assert_eq!(choose(&wanted, &all), Verdict::Nothing);
        }
    }

    #[test]
    fn a_single_track_of_an_album_is_enough_with_the_right_names() {
        let all = [found("a-1", "Blue", "Joni Mitchell", 10, 1971)];
        let verdict = choose(&wanted("Blue", "Joni Mitchell", 1, None), &all);
        assert_eq!(release(verdict), "a-1");
    }

    #[test]
    fn missing_names_are_not_searched() {
        assert!(!has_names(&wanted("[Unknown Album]", "Queen", 1, None)));
        assert!(!has_names(&wanted("Jazz", "", 1, None)));
        assert!(has_names(&wanted("Jazz", "Queen", 1, None)));
    }
}
