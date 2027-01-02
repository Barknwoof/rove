//! Similar artists, and artists worth hearing, from the listener's own library and history. No network is needed.
//!
//! How close two artists are is a weighted sum. Every part goes from 0 to 1, and the weights are fixed (ARCHITECTURE.md
//! section 9). The sum has a meaning only next to other sums.

use std::collections::{BTreeMap, HashMap};

use rove_db::repo::browse::{self, ArtistRow};
use rove_db::repo::stats::TASTE_HALF_LIFE_MS;
use rove_db::repo::{plays, similar};
use rove_db::{DbError, rusqlite::Connection};

/// Shared genres, where a rare one counts for more than one that many artists have.
pub const GENRE_WEIGHT: f64 = 0.40;
/// Named on the same songs, or one on an album of the other.
pub const CREDIT_WEIGHT: f64 = 0.25;
/// Heard in the same session.
pub const SESSION_WEIGHT: f64 = 0.15;
/// On the same playlist made by hand.
pub const PLAYLIST_WEIGHT: f64 = 0.10;
/// Albums from the same years. It adds to other parts and makes nobody similar by itself.
pub const YEAR_WEIGHT: f64 = 0.10;
/// What a server or service says, if anything. It comes on top, so nothing is missing without it.
pub const OUTSIDE_WEIGHT: f64 = 0.40;

/// This many songs, sessions or playlists together give half of their part.
const HALF_CREDITS: f64 = 2.0;
const HALF_SESSIONS: f64 = 4.0;
const HALF_PLAYLISTS: f64 = 1.0;
/// One session together can be chance.
const MIN_SESSIONS: u32 = 2;
/// Older sessions are not looked at.
const SESSIONS: u32 = 200;
/// Longer playlists hold a bit of everything.
const LONGEST_PLAYLIST: u32 = 300;
/// So far apart, years add nothing.
const YEARS_APART: f64 = 20.0;
/// How many shared genres are given as reasons.
const GENRES_NAMED: usize = 2;

/// An artist heard no more often than this is still worth recommending. Skips are not counted.
pub const HARDLY_HEARD: u32 = 2;
/// How many liked artists a recommendation can start from.
const SEEDS: usize = 12;
/// What a favourite artist adds to being liked. A play that was completed just now adds 1.
const FAVOURITE_ARTIST: f64 = 5.0;
/// The same for each favourite song or album...
const FAVOURITE_ITEM: f64 = 1.0;
/// ...up to this many.
const FAVOURITE_ITEMS: u32 = 5;
/// The least liked artist to start from counts this much, and the most liked one 1.
const LEAST_SEED: f64 = 0.5;
/// By how much chance can raise a score. It changes each day, so that the list does not stay the same for ever.
const DAILY_CHANCE: f64 = 0.15;
/// An artist is left out if most of its last plays were skips...
const LAST_PLAYS: u32 = 3;
/// ...and not longer ago than this.
const SKIPS_LAST_MS: i64 = 180 * DAY_MS;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Why an artist is there. A client turns it into words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// By its name as shown.
    SharesGenre {
        name: String,
    },
    CreditedTogether {
        tracks: u32,
    },
    PlayedTogether {
        sessions: u32,
    },
    SamePlaylist {
        playlists: u32,
    },
    /// Something outside Rove says so, for example a web service.
    Outside {
        signal: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Similar {
    pub artist: ArtistRow,
    pub score: f64,
    /// The strongest first. Never empty.
    pub reasons: Vec<Reason>,
}

/// What recommendations rest on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// On what was heard, and on favourites if there are any.
    Listening,
    /// On favourites alone, because nothing liked was heard yet.
    Favourites,
    /// Nothing is known of the listener's taste yet.
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recommended {
    pub artist: ArtistRow,
    /// The liked artist it is close to.
    pub near: ArtistRow,
    /// Why the two are close, the strongest first. Never empty.
    pub reasons: Vec<Reason>,
}

/// If there are none although `basis` is not `Nothing`, no artist that was hardly heard is close to a liked one.
#[derive(Clone, Debug, PartialEq)]
pub struct Recommendations {
    pub basis: Basis,
    pub artists: Vec<Recommended>,
}

/// The artists closest to one, which is given by the id of its row. `None` if there is no such artist at a source in use.
pub fn similar(
    conn: &Connection,
    artist: i64,
    limit: usize,
) -> Result<Option<Vec<Similar>>, DbError> {
    let library = Library::read(conn)?;
    let Some(&seed) = library.by_row.get(&artist) else {
        return Ok(None);
    };
    if library.people[seed].nobody {
        return Ok(Some(Vec::new()));
    }
    let mut close = library.close_to(conn, seed)?;
    close.sort_by(|a, b| {
        let identity = |who: &Close| library.people[who.person].identity;
        b.score
            .total_cmp(&a.score)
            .then_with(|| identity(a).cmp(&identity(b)))
    });
    close.truncate(limit);
    let found = close.into_iter().map(|close| {
        Ok(Similar {
            artist: library.shown(conn, close.person)?,
            score: close.score,
            reasons: close.reasons,
        })
    });
    found.collect::<Result<_, _>>().map(Some)
}

/// Artists in the library that the listener has hardly heard and that are close to liked ones.
///
/// On one day, the same database always gives the same answer.
pub fn recommended(
    conn: &Connection,
    now_ms: i64,
    limit: usize,
) -> Result<Recommendations, DbError> {
    let library = Library::read(conn)?;
    let listeners = library.liking(conn, now_ms)?;
    let mut seeds: Vec<usize> = (0..library.people.len())
        .filter(|&who| !library.people[who].nobody && listeners[who].liked > 0.0)
        .collect();
    seeds.sort_by(|&a, &b| {
        (listeners[b].liked.total_cmp(&listeners[a].liked))
            .then_with(|| library.people[a].identity.cmp(&library.people[b].identity))
    });
    seeds.truncate(SEEDS);
    let Some(&first) = seeds.first() else {
        return Ok(Recommendations {
            basis: Basis::Nothing,
            artists: Vec::new(),
        });
    };
    let basis = if seeds.iter().any(|&seed| listeners[seed].heard > 0) {
        Basis::Listening
    } else {
        Basis::Favourites
    };

    let offset_ms = i64::from(plays::utc_offset_min(conn, now_ms)?) * 60_000;
    let day = now_ms.saturating_add(offset_ms).div_euclid(DAY_MS);
    let mut picks = Vec::new();
    for (place, &seed) in seeds.iter().enumerate() {
        let liked = listeners[seed].liked / listeners[first].liked;
        let weight = LEAST_SEED + (1.0 - LEAST_SEED) * liked;
        for mut close in library.close_to(conn, seed)? {
            let (person, heard) = (&library.people[close.person], &listeners[close.person]);
            let known = heard.heard > HARDLY_HEARD || person.starred;
            if !known && !seeds.contains(&close.person) {
                let chance = 1.0 + DAILY_CHANCE * chance(day, person.identity);
                close.score *= weight * chance;
                picks.push((place, close));
            }
        }
    }
    let artists = choose(picks, seeds.len(), limit, |who| {
        let skipped = listeners[who].skips > 0 && library.skipped_lately(conn, who, now_ms)?;
        Ok(!skipped)
    })?;
    let artists = artists.into_iter().map(|(place, close)| {
        Ok(Recommended {
            artist: library.shown(conn, close.person)?,
            near: library.shown(conn, seeds[place])?,
            reasons: close.reasons,
        })
    });
    Ok(Recommendations {
        basis,
        artists: artists.collect::<Result<_, DbError>>()?,
    })
}

/// Takes the best first. Each time a seed was used its others count for less, so that it does not fill the list.
fn choose(
    mut picks: Vec<(usize, Close)>,
    seeds: usize,
    limit: usize,
    wanted: impl Fn(usize) -> Result<bool, DbError>,
) -> Result<Vec<(usize, Close)>, DbError> {
    let mut used = vec![0_u32; seeds];
    let mut chosen = Vec::new();
    while chosen.len() < limit {
        let score = |pick: &(usize, Close)| pick.1.score / f64::from(1 + used[pick.0]);
        // `>` keeps the earlier one of two equals, and the order of the picks is fixed.
        let best = (0..picks.len()).reduce(|best, next| {
            if score(&picks[next]) > score(&picks[best]) {
                next
            } else {
                best
            }
        });
        let Some(best) = best else { break };
        let (place, close) = picks.swap_remove(best);
        picks.retain(|pick| pick.1.person != close.person);
        if wanted(close.person)? {
            used[place] += 1;
            chosen.push((place, close));
        }
    }
    Ok(chosen)
}

/// One artist, whatever number of sources it is at.
#[derive(Default)]
struct Person {
    identity: i64,
    rows: Vec<i64>,
    /// The row to show: one with a picture if there is any.
    shown: i64,
    has_cover: bool,
    starred: bool,
    /// Stands for no one in particular, such as "Various Artists".
    nobody: bool,
    /// (place in [`Library::genres`], share of this artist's genres), by place.
    genres: Vec<(usize, f64)>,
    year: Option<f64>,
}

struct Genre {
    name: String,
    /// 1 for one that a single artist has, and near 0 for one that all have.
    rarity: f64,
}

struct Library {
    people: Vec<Person>,
    by_row: HashMap<i64, usize>,
    by_identity: HashMap<i64, usize>,
    /// Merged identities, which old plays still name.
    merged: BTreeMap<i64, i64>,
    genres: Vec<Genre>,
}

/// An artist close to the one in question.
struct Close {
    person: usize,
    score: f64,
    reasons: Vec<Reason>,
}

/// What binds one artist to the one in question, apart from genres and years.
#[derive(Default)]
struct Bond {
    tracks: u32,
    sessions: u32,
    playlists: u32,
    outside: Option<(f64, String)>,
}

/// What the listener did with one artist.
#[derive(Clone, Copy, Default)]
struct Listener {
    liked: f64,
    /// Plays that were not skipped.
    heard: u32,
    skips: u32,
}

impl Library {
    fn read(conn: &Connection) -> Result<Self, DbError> {
        let mut library = Self {
            people: Vec::new(),
            by_row: HashMap::new(),
            by_identity: HashMap::new(),
            merged: similar::merged(conn)?,
            genres: Vec::new(),
        };
        for entry in similar::artists(conn)? {
            let next = library.people.len();
            let place = *library.by_identity.entry(entry.identity).or_insert(next);
            if place == next {
                library.people.push(Person {
                    identity: entry.identity,
                    shown: entry.id,
                    has_cover: entry.has_cover,
                    nobody: is_nobody(&entry.name),
                    ..Person::default()
                });
            }
            let person = &mut library.people[place];
            person.rows.push(entry.id);
            person.starred |= entry.starred;
            if entry.has_cover && !person.has_cover {
                (person.shown, person.has_cover) = (entry.id, true);
            }
            library.by_row.insert(entry.id, place);
        }
        library.read_genres(conn)?;
        let mut years: HashMap<usize, Vec<f64>> = HashMap::new();
        for (row, year) in similar::years(conn)? {
            if let Some(&place) = library.by_row.get(&row) {
                years.entry(place).or_default().push(year);
            }
        }
        for (place, years) in years {
            let count = years.len() as f64;
            library.people[place].year = Some(years.into_iter().sum::<f64>() / count);
        }
        Ok(library)
    }

    fn read_genres(&mut self, conn: &Connection) -> Result<(), DbError> {
        let genres = similar::genres(conn)?;
        let places: HashMap<&str, usize> =
            genres.names.keys().map(String::as_str).zip(0..).collect();
        let mut songs: Vec<BTreeMap<usize, u32>> = vec![BTreeMap::new(); self.people.len()];
        for (row, key, count) in &genres.counts {
            if let (Some(&place), Some(&genre)) = (self.by_row.get(row), places.get(key.as_str())) {
                *songs[place].entry(genre).or_default() += count;
            }
        }
        let mut artists = vec![0_u32; genres.names.len()];
        for (person, songs) in self.people.iter_mut().zip(songs) {
            let all: f64 = songs.values().map(|&count| f64::from(count)).sum();
            for (genre, count) in songs {
                artists[genre] += 1;
                person.genres.push((genre, f64::from(count) / all));
            }
        }
        let most = (self.people.len() as f64 + 1.0).ln();
        self.genres = (genres.names.into_values().zip(artists))
            .map(|(name, artists)| Genre {
                name,
                rarity: if artists == 0 {
                    0.0
                } else {
                    1.0 - f64::from(artists).ln() / most
                },
            })
            .collect();
        Ok(())
    }

    /// Everyone with something in common with an artist, in no useful but a fixed order.
    fn close_to(&self, conn: &Connection, seed: usize) -> Result<Vec<Close>, DbError> {
        let bonds = self.bonds(conn, seed)?;
        let none = Bond::default();
        let others = (0..self.people.len()).filter(|&who| who != seed && !self.people[who].nobody);
        Ok(others
            .filter_map(|who| self.compare(seed, who, bonds.get(&who).unwrap_or(&none)))
            .collect())
    }

    fn bonds(&self, conn: &Connection, seed: usize) -> Result<HashMap<usize, Bond>, DbError> {
        let mut bonds: HashMap<usize, Bond> = HashMap::new();
        let Person { identity, rows, .. } = &self.people[seed];
        // An artist at two sources can come twice, and then the larger number is the true one.
        for (row, tracks) in similar::credited_with(conn, rows)? {
            if let Some(&place) = self.by_row.get(&row) {
                let bond = bonds.entry(place).or_default();
                bond.tracks = bond.tracks.max(tracks);
            }
        }
        for (row, playlists) in similar::listed_with(conn, rows, LONGEST_PLAYLIST)? {
            if let Some(&place) = self.by_row.get(&row) {
                let bond = bonds.entry(place).or_default();
                bond.playlists = bond.playlists.max(playlists);
            }
        }
        for (identity, sessions) in similar::played_with(conn, rows, SESSIONS)? {
            if let Some(place) = self.place_of(identity) {
                let bond = bonds.entry(place).or_default();
                bond.sessions = bond.sessions.max(sessions);
            }
        }
        let others = self.merged.iter().filter(|(_, now)| *now == identity);
        for from in others.map(|(old, _)| old).chain([identity]) {
            for edge in similar::artist_edges(conn, *from)? {
                let score = edge.score.clamp(0.0, 1.0);
                let Some(place) = self.place_of(edge.to).filter(|_| score > 0.0) else {
                    continue;
                };
                let bond = bonds.entry(place).or_default();
                if bond.outside.as_ref().is_none_or(|known| known.0 < score) {
                    bond.outside = Some((score, edge.signal));
                }
            }
        }
        Ok(bonds)
    }

    fn place_of(&self, identity: i64) -> Option<usize> {
        let now = self.merged.get(&identity).unwrap_or(&identity);
        self.by_identity.get(now).copied()
    }

    /// `None` if nothing binds the two.
    fn compare(&self, seed: usize, who: usize, bond: &Bond) -> Option<Close> {
        let (seed, other) = (&self.people[seed], &self.people[who]);
        let mut parts: Vec<(f64, Reason)> = Vec::new();

        let mut shared = Vec::new();
        for &(genre, share) in &seed.genres {
            if let Ok(at) = other.genres.binary_search_by_key(&genre, |genre| genre.0) {
                let part = share.min(other.genres[at].1) * self.genres[genre].rarity;
                shared.push((GENRE_WEIGHT * part, genre));
            }
        }
        shared.sort_by(|a, b| b.0.total_cmp(&a.0));
        let unnamed: f64 = shared.iter().skip(GENRES_NAMED).map(|genre| genre.0).sum();
        for &(part, genre) in shared.iter().take(GENRES_NAMED) {
            let name = self.genres[genre].name.clone();
            parts.push((part, Reason::SharesGenre { name }));
        }
        if bond.tracks > 0 {
            let part = CREDIT_WEIGHT * grow(bond.tracks, HALF_CREDITS);
            let tracks = bond.tracks;
            parts.push((part, Reason::CreditedTogether { tracks }));
        }
        if bond.sessions >= MIN_SESSIONS {
            let part = SESSION_WEIGHT * grow(bond.sessions, HALF_SESSIONS);
            let sessions = bond.sessions;
            parts.push((part, Reason::PlayedTogether { sessions }));
        }
        if bond.playlists > 0 {
            let part = PLAYLIST_WEIGHT * grow(bond.playlists, HALF_PLAYLISTS);
            let playlists = bond.playlists;
            parts.push((part, Reason::SamePlaylist { playlists }));
        }
        if let Some((score, signal)) = &bond.outside {
            let signal = signal.clone();
            parts.push((OUTSIDE_WEIGHT * score, Reason::Outside { signal }));
        }
        if parts.is_empty() {
            return None;
        }
        let years = match (seed.year, other.year) {
            (Some(a), Some(b)) => YEAR_WEIGHT * (1.0 - (a - b).abs() / YEARS_APART).max(0.0),
            _ => 0.0,
        };
        parts.sort_by(|a, b| b.0.total_cmp(&a.0));
        Some(Close {
            person: who,
            score: parts.iter().map(|part| part.0).sum::<f64>() + unnamed + years,
            reasons: parts.into_iter().map(|part| part.1).collect(),
        })
    }

    /// What the listener thinks of each artist, in the order of `people`.
    fn liking(&self, conn: &Connection, now_ms: i64) -> Result<Vec<Listener>, DbError> {
        let mut all = vec![Listener::default(); self.people.len()];
        let mut counted = vec![None; self.people.len()];
        for song in similar::heard(conn)? {
            let Some(&place) = self.by_row.get(&song.artist) else {
                continue;
            };
            // The same song can come from several sources, one right after the other.
            if counted[place].replace(song.track_identity) == Some(song.track_identity) {
                continue;
            }
            let age_ms = now_ms.saturating_sub(song.taste_ms).max(0) as f64;
            let one = &mut all[place];
            one.liked += song.taste * 0.5_f64.powf(age_ms / TASTE_HALF_LIFE_MS as f64);
            one.heard += song.plays.saturating_sub(song.skips);
            one.skips += song.skips;
        }
        let mut items = vec![0_u32; self.people.len()];
        for (row, count) in similar::favourites(conn)? {
            if let Some(&place) = self.by_row.get(&row) {
                items[place] = items[place].max(count);
            }
        }
        for ((one, person), items) in all.iter_mut().zip(&self.people).zip(items) {
            one.liked += FAVOURITE_ITEM * f64::from(items.min(FAVOURITE_ITEMS));
            if person.starred {
                one.liked += FAVOURITE_ARTIST;
            }
        }
        Ok(all)
    }

    fn skipped_lately(&self, conn: &Connection, who: usize, now_ms: i64) -> Result<bool, DbError> {
        let since_ms = now_ms.saturating_sub(SKIPS_LAST_MS);
        let rows = &self.people[who].rows;
        let (plays, skips) = similar::last_skips(conn, rows, since_ms, LAST_PLAYS)?;
        Ok(skips * 2 > plays)
    }

    fn shown(&self, conn: &Connection, who: usize) -> Result<ArtistRow, DbError> {
        browse::artist(conn, self.people[who].shown)?.ok_or(DbError::NotFound("artist"))
    }
}

/// Grows from 0 towards 1 and reaches a half at `half`.
fn grow(count: u32, half: f64) -> f64 {
    let count = f64::from(count);
    count / (count + half)
}

/// Names that taggers use when there is no artist to name.
fn is_nobody(name: &str) -> bool {
    let letters = name.chars().filter(|letter| letter.is_alphanumeric());
    let plain: String = letters.flat_map(char::to_lowercase).collect();
    matches!(
        plain.as_str(),
        "" | "various" | "variousartists" | "va" | "unknown" | "unknownartist" | "noartist"
    )
}

/// A number from 0 to 1 that looks random but follows from the day and the artist (the mixing step of SplitMix64).
fn chance(day: i64, identity: i64) -> f64 {
    let mut mixed = (day as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(identity as u64);
    for (shift, factor) in [(30, 0xBF58_476D_1CE4_E5B9), (27, 0x94D0_49BB_1331_11EB)] {
        mixed = (mixed ^ (mixed >> shift)).wrapping_mul(factor);
    }
    (mixed ^ (mixed >> 31)) as f64 / u64::MAX as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_mean_nobody() {
        for name in [
            "Various Artists",
            "VA",
            "V.A.",
            "[unknown]",
            "<Unknown Artist>",
            "  ",
        ] {
            assert!(is_nobody(name), "{name}");
        }
        for name in ["Vangelis", "Various Cruelties", "Ева"] {
            assert!(!is_nobody(name), "{name}");
        }
    }

    #[test]
    fn a_seed_that_was_used_steps_back() {
        let close = |person, score| Close {
            person,
            score,
            reasons: Vec::new(),
        };
        let picks = vec![
            (0, close(1, 1.0)),
            (0, close(2, 0.9)),
            (0, close(3, 0.8)),
            (1, close(4, 0.5)),
            (1, close(2, 0.1)),
        ];
        let chosen = choose(picks, 2, 3, |who| Ok(who != 3)).unwrap();
        let chosen: Vec<_> = chosen
            .iter()
            .map(|(seed, who)| (*seed, who.person))
            .collect();
        assert_eq!(chosen, [(0, 1), (1, 4), (0, 2)]);
    }

    #[test]
    fn chance_stays_within_its_range_and_changes_daily() {
        let values: Vec<f64> = (0..1000).map(|day| chance(day, 7)).collect();
        assert!(values.iter().all(|value| (0.0..=1.0).contains(value)));
        assert!((values.iter().sum::<f64>() / 1000.0 - 0.5).abs() < 0.05);
        assert!(values.windows(2).all(|pair| pair[0] != pair[1]));
    }
}
