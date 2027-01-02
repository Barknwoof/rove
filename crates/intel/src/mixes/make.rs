//! One function for each kind of mix.

use std::collections::{HashMap, HashSet};

use rove_db::repo::mixes::Song;

use super::draw::{Lots, spread, take};
use super::library::{Leads, Library, Near};
use super::{DAY_MS, Mix, MixKind, Reason};

/// How many songs a mix has at most.
const SONGS: usize = 50;
/// A mix that is drawn from many songs needs this many.
const LEAST_DRAWN: usize = 25;
/// A list that follows from the history or a date needs this many.
const LEAST_LISTED: usize = 10;
/// Songs of one artist, while there are enough artists.
const PER_ARTIST: usize = 3;
const PER_ARTIST_IN_DECADE: usize = 2;
/// Mixes of each kind that there can be many of.
const ARTISTS: usize = 6;
const GENRES: usize = 6;
const ALBUMS: usize = 4;

const ON_REPEAT_MS: i64 = 30 * DAY_MS;
const RECENTLY_ADDED_MS: i64 = 90 * DAY_MS;
const FORGOTTEN_MS: i64 = 180 * DAY_MS;
/// This often heard to the end, a song counts as liked once.
const ONCE_LIKED: u32 = 3;
/// Liked songs in the mix for the listener. The others are unheard.
const KNOWN: usize = 30;
/// Songs by the artist of an artist mix.
const OWN: usize = 15;
/// Songs with less in common than this are not like the artist.
const ALIKE: f64 = 0.15;

/// Names that stand for no one, in lower case.
const NO_ARTIST: [&str; 6] = [
    "various artists",
    "various",
    "unknown artist",
    "[unknown artist]",
    "unknown",
    "va",
];
const NO_GENRE: [&str; 4] = ["unknown", "other", "misc", "none"];

type Pick<'a> = (&'a Song, Reason);

pub(super) fn all(library: &Library) -> Vec<Mix> {
    let single = [
        for_you,
        on_repeat,
        discovery,
        recently_added,
        forgotten,
        most_played,
        unfinished,
        random_albums,
    ];
    let mut mixes: Vec<Mix> = single.iter().filter_map(|make| make(library)).collect();
    mixes.extend(artists(library));
    mixes.extend(genres(library));
    mixes.extend(decades(library));
    mixes
}

fn mix(kind: MixKind, subject: String, picks: Vec<Pick<'_>>, least: usize) -> Option<Mix> {
    (picks.len() >= least).then(|| Mix {
        kind,
        subject,
        picks: picks
            .into_iter()
            .map(|(song, reason)| (song.id, reason))
            .collect(),
    })
}

fn lead_of(pick: &Pick<'_>) -> Option<i64> {
    pick.0.lead()
}

fn lots(library: &Library, kind: MixKind) -> Lots {
    Lots::new(&kind.code(), library.today.day)
}

/// Limits each artist and keeps an artist's songs apart. For picks in the order in which they are wanted.
fn arranged(picks: &[Pick<'_>], cap: usize, least: usize, want: usize) -> Vec<(i64, Reason)> {
    spread(take(picks, lead_of, cap, least, want), lead_of)
        .into_iter()
        .map(|(song, reason)| (song.id, reason))
        .collect()
}

fn drawn(kind: MixKind, subject: String, picks: &[Pick<'_>], cap: usize) -> Option<Mix> {
    (picks.len() >= LEAST_DRAWN).then(|| Mix {
        kind,
        subject,
        picks: arranged(picks, cap, LEAST_DRAWN, SONGS),
    })
}

/// Unheard songs near what is liked, the nearest most likely first.
fn unheard_near(library: &Library, lots: Lots) -> Vec<Pick<'_>> {
    let near = library.songs.iter().filter_map(|song| {
        let wanted = library.unheard(song) && song.starred_ms.is_none() && library.welcome(song);
        let (score, near) = library.near(song).filter(|_| wanted)?;
        let reason = match near {
            Near::Artist(id) => Reason::SharesArtist(library.artist_name(id)),
            Near::Genre(id) => Reason::SharesGenre(library.genre_name(id)),
        };
        Some((song, reason, score))
    });
    lots.draw(near, |near| near.0.identity, |near| near.2 * near.2)
        .into_iter()
        .map(|(song, reason, _)| (song, reason))
        .collect()
}

fn for_you(library: &Library) -> Option<Mix> {
    let kind = MixKind::ForYou;
    let lots = lots(library, kind);
    let liked = library.songs.iter().filter_map(|song| {
        let plays = song.heard.map_or(0, |heard| heard.completions);
        let reason = if song.starred_ms.is_some() {
            Reason::Favourite
        } else if plays > 0 {
            Reason::Played { times: plays }
        } else if song.rating >= Some(4) {
            Reason::Favourite
        } else {
            return None;
        };
        Some((song, reason))
    });
    let liked = lots.draw(liked, |pick| pick.0.identity, |pick| library.liking(pick.0));
    let known = take(&liked, lead_of, PER_ARTIST, LEAST_LISTED, KNOWN);
    let new = unheard_near(library, lots);
    let new = take(&new, lead_of, PER_ARTIST, LEAST_LISTED, SONGS - KNOWN);
    if known.len() < LEAST_LISTED || known.len() + new.len() < LEAST_DRAWN {
        return None;
    }
    let both: Vec<Pick<'_>> = known.into_iter().chain(new).collect();
    let mixed = lots.draw(both, |pick| pick.0.identity, |_| 1.0);
    mix(kind, String::new(), spread(mixed, lead_of), LEAST_DRAWN)
}

fn discovery(library: &Library) -> Option<Mix> {
    let kind = MixKind::Discovery;
    let near = unheard_near(library, lots(library, kind));
    drawn(kind, String::new(), &near, PER_ARTIST)
}

fn on_repeat(library: &Library) -> Option<Mix> {
    let since = library.today.now_ms.saturating_sub(ON_REPEAT_MS);
    // How often, and when last.
    let mut plays: HashMap<i64, (u32, i64)> = HashMap::new();
    for play in &library.completions {
        if play.started_ms >= since {
            let (times, last) = plays.entry(play.identity).or_default();
            *times += 1;
            *last = play.started_ms;
        }
    }
    ranked(library, MixKind::OnRepeat, |song| {
        plays.get(&song.identity).copied()
    })
}

fn most_played(library: &Library) -> Option<Mix> {
    ranked(library, MixKind::MostPlayed, |song| {
        song.heard.map(|heard| (heard.completions, heard.last_ms))
    })
}

/// By how often songs were heard to the end, at least twice, and then by when.
fn ranked(
    library: &Library,
    kind: MixKind,
    plays: impl Fn(&Song) -> Option<(u32, i64)>,
) -> Option<Mix> {
    let mut found: Vec<(&Song, u32, i64)> = library
        .songs
        .iter()
        .filter_map(|song| plays(song).map(|(times, last)| (song, times, last)))
        .filter(|(_, times, _)| *times >= 2)
        .collect();
    found.sort_by_key(|(song, times, last)| (std::cmp::Reverse((*times, *last)), song.id));
    let picks = found.into_iter().take(SONGS);
    let picks = picks.map(|(song, times, _)| (song, Reason::Played { times }));
    mix(kind, String::new(), picks.collect(), LEAST_LISTED)
}

fn recently_added(library: &Library) -> Option<Mix> {
    let now = library.today.now_ms;
    let mut found: Vec<(&Song, i64)> = library
        .songs
        .iter()
        .filter_map(|song| Some((song, song.added_ms?)))
        .filter(|(_, added)| now.saturating_sub(*added) < RECENTLY_ADDED_MS)
        .collect();
    // A server gives the tracks of an album slightly different times, so an album is as new as its newest track.
    let mut albums: HashMap<i64, i64> = HashMap::new();
    for (song, added) in &found {
        if let Some(album) = song.album {
            let newest = albums.entry(album).or_insert(*added);
            *newest = (*newest).max(*added);
        }
    }
    found.sort_by_key(|(song, added)| {
        let newest = song
            .album
            .and_then(|album| albums.get(&album))
            .unwrap_or(added);
        let in_album = (song.disc, song.number.is_none(), song.number, song.id);
        (std::cmp::Reverse((*newest, song.album)), in_album)
    });
    let picks = found.into_iter().take(SONGS).map(|(song, added)| {
        let days_ago = days(now.saturating_sub(added));
        (song, Reason::Added { days_ago })
    });
    mix(
        MixKind::RecentlyAdded,
        String::new(),
        picks.collect(),
        LEAST_LISTED,
    )
}

fn days(ms: i64) -> u32 {
    u32::try_from((ms / DAY_MS).max(0)).unwrap_or(u32::MAX)
}

fn forgotten(library: &Library) -> Option<Mix> {
    let now = library.today.now_ms;
    let long_ago = |ms: i64| now.saturating_sub(ms) >= FORGOTTEN_MS;
    let mut found: Vec<(Pick<'_>, f64)> = library
        .songs
        .iter()
        .filter_map(|song| {
            let marked = song.starred_ms.is_some() || song.rating >= Some(4);
            let Some(heard) = song.heard else {
                // Rove never saw it played. An old favourite is the best guess there is before there is a history.
                let old = song.starred_ms.is_some_and(long_ago);
                return old.then_some(((song, Reason::Favourite), 0.0));
            };
            let liked = marked || heard.completions >= ONCE_LIKED;
            let quiet = Reason::PlayedButQuiet {
                plays: heard.completions,
                days_silent: days(now.saturating_sub(heard.last_ms)),
            };
            let forgotten = liked && long_ago(heard.last_ms) && !heard.last_skipped;
            // Its taste as it was then, which is what was forgotten.
            forgotten.then_some(((song, quiet), heard.taste))
        })
        .filter(|((song, _), _)| song.rating.is_none_or(|stars| stars > 2))
        .collect();
    found.sort_by(|(a, a_taste), (b, b_taste)| {
        b_taste
            .total_cmp(a_taste)
            .then(a.0.starred_ms.cmp(&b.0.starred_ms))
            .then(a.0.id.cmp(&b.0.id))
    });
    let picks = found.into_iter().take(SONGS).map(|(pick, _)| pick);
    mix(
        MixKind::ForgottenFavourites,
        String::new(),
        picks.collect(),
        LEAST_LISTED,
    )
}

fn unfinished(library: &Library) -> Option<Mix> {
    let albums = library.unfinished.iter().take(ALBUMS);
    let picks = albums.flat_map(|album| {
        let tracks = library.albums.get(&album.album).into_iter().flatten();
        let reason = Reason::UnfinishedAlbum {
            done: album.done,
            of: album.of,
        };
        tracks.map(move |song| (song, reason.clone()))
    });
    mix(MixKind::UnfinishedAlbums, String::new(), picks.collect(), 1)
}

fn random_albums(library: &Library) -> Option<Mix> {
    let kind = MixKind::RandomAlbums;
    let albums = library.whole_albums();
    // With so few albums there is nothing to draw.
    if albums.len() <= ALBUMS {
        return None;
    }
    let drawn = lots(library, kind).draw(albums, |id| *id, |_| 1.0);
    let tracks = drawn
        .iter()
        .take(ALBUMS)
        .filter_map(|id| library.albums.get(id));
    let picks = tracks.flatten().map(|song| (song, Reason::ByLot)).collect();
    mix(kind, String::new(), picks, 1)
}

fn genres(library: &Library) -> Vec<Mix> {
    let mut songs: HashMap<i64, Vec<&Song>> = HashMap::new();
    for song in library.songs.iter().filter(|song| library.welcome(song)) {
        for genre in &song.genres {
            songs.entry(*genre).or_default().push(song);
        }
    }
    let liked = |id: &i64| library.liked_genres.get(id).copied().unwrap_or(0.0);
    let mut genres: Vec<(i64, Vec<&Song>)> = songs
        .into_iter()
        .filter(|(id, songs)| {
            let name = library.genre_name(*id).to_lowercase();
            songs.len() >= LEAST_DRAWN && !NO_GENRE.contains(&name.as_str())
        })
        .collect();
    genres.sort_by(|(a, a_songs), (b, b_songs)| {
        (liked(b).total_cmp(&liked(a)))
            .then(b_songs.len().cmp(&a_songs.len()))
            .then(a.cmp(b))
    });
    let genres = genres.into_iter().take(GENRES);
    genres
        .filter_map(|(id, songs)| {
            let kind = MixKind::Genre(id);
            let name = library.genre_name(id);
            let songs = known_and_new(library, kind, songs);
            let reason = |song| (song, Reason::SharesGenre(name.clone()));
            let picks: Vec<Pick<'_>> = songs.into_iter().map(reason).collect();
            drawn(kind, name.clone(), &picks, PER_ARTIST)
        })
        .collect()
}

fn decades(library: &Library) -> Vec<Mix> {
    let mut songs: HashMap<i32, Vec<&Song>> = HashMap::new();
    for song in library.songs.iter().filter(|song| library.welcome(song)) {
        // Anything else is a mistake in the tags.
        if let Some(year) = song.year.filter(|year| (1900..2200).contains(year)) {
            songs.entry(year - year % 10).or_default().push(song);
        }
    }
    songs
        .into_iter()
        .filter_map(|(decade, songs)| {
            let kind = MixKind::Decade(decade);
            let songs = known_and_new(library, kind, songs).into_iter();
            let picks: Vec<Pick<'_>> = songs
                .map(|song| (song, Reason::FromDecade(decade)))
                .collect();
            drawn(kind, String::new(), &picks, PER_ARTIST_IN_DECADE)
        })
        .collect()
}

/// Draws so that liked songs and songs near them come more often, and every song can come.
fn known_and_new<'a>(library: &Library, kind: MixKind, songs: Vec<&'a Song>) -> Vec<&'a Song> {
    lots(library, kind).draw(
        songs,
        |song| song.identity,
        |song| {
            let near = library.near(song).map_or(0.0, |(score, _)| score);
            1.0 + 2.0 * library.liking(song).clamp(0.0, 2.0) + 2.0 * near
        },
    )
}

fn artists(library: &Library) -> Vec<Mix> {
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for song in &library.songs {
        for artist in song.leads() {
            *counts.entry(*artist).or_default() += 1;
        }
    }
    counts.retain(|id, _| {
        let name = library.artist_name(*id).to_lowercase();
        !name.is_empty() && !NO_ARTIST.contains(&name.as_str())
    });
    let mut seeds: Vec<(i64, f64)> = library
        .liked_artists
        .iter()
        .filter(|(id, _)| counts.contains_key(id))
        .map(|(id, liking)| (*id, *liking))
        .collect();
    seeds.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    // While little is known of the listener, artists with many songs fill the places, others every day.
    let liked: HashSet<i64> = seeds.iter().map(|(id, _)| *id).collect();
    let mut others: Vec<(i64, usize)> = counts
        .into_iter()
        .filter(|(id, count)| *count >= PER_ARTIST && !liked.contains(id))
        .collect();
    others.sort_unstable();
    let others = Lots::new("artists", library.today.day).draw(
        others,
        |(id, _)| *id,
        |(_, count)| *count as f64,
    );
    let rare = rarity(library);
    let seeds = seeds.into_iter().map(|(id, _)| id);
    seeds
        .chain(others.into_iter().map(|(id, _)| id))
        // An artist without songs like theirs gives no mix. Do not search the whole library for one that does.
        .take(ARTISTS * 2)
        .filter_map(|id| artist(library, id, &rare))
        .take(ARTISTS)
        .collect()
}

/// How much sharing a genre says: little if most songs have it.
fn rarity(library: &Library) -> HashMap<i64, f64> {
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for genre in library.songs.iter().flat_map(|song| &song.genres) {
        *counts.entry(*genre).or_default() += 1;
    }
    let all = library.songs.len() as f64;
    counts
        .into_iter()
        .map(|(id, count)| (id, (1.0 + all / count as f64).ln()))
        .collect()
}

/// Songs of an artist, and songs that have something in common with them: a shared artist, genres weighted by rarity and
/// then by distance in years, or sessions in which both were heard. The weights are fixed (ARCHITECTURE.md section 9).
fn artist(library: &Library, seed: i64, rare: &HashMap<i64, f64>) -> Option<Mix> {
    let kind = MixKind::Artist(seed);
    let name = library.artist_name(seed);
    let (own, others): (Vec<&Song>, Vec<&Song>) = library
        .songs
        .iter()
        .filter(|song| library.welcome(song))
        .partition(|song| song.artists.contains(&seed));
    let friends: HashSet<i64> = own
        .iter()
        .flat_map(|song| song.leads())
        .filter(|id| {
            let friend = library.artist_name(**id).to_lowercase();
            **id != seed && !NO_ARTIST.contains(&friend.as_str())
        })
        .copied()
        .collect();
    // The share of the artist's songs that have each genre.
    let mut genres: HashMap<i64, f64> = HashMap::new();
    for genre in own.iter().flat_map(|song| &song.genres) {
        *genres.entry(*genre).or_default() += 1.0 / own.len() as f64;
    }
    let weight = |id: &i64| rare.get(id).copied().unwrap_or(0.0);
    let whole: f64 = genres.iter().map(|(id, share)| share * weight(id)).sum();
    let mut years: Vec<i32> = own.iter().filter_map(|song| song.year).collect();
    years.sort_unstable();
    let year = years.get(years.len() / 2).copied();
    let together = together(library, &own);

    let alike = others.into_iter().filter_map(|song| {
        let friend = song.leads().iter().find(|id| friends.contains(id));
        let shared = (song.genres.iter())
            .filter_map(|id| Some((*id, genres.get(id)? * weight(id))))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let sum: f64 = (song.genres.iter())
            .filter_map(|id| Some(genres.get(id)? * weight(id)))
            .sum();
        let years_apart = year.zip(song.year).map_or(15, |(a, b)| (a - b).abs());
        let time = 0.5 + 0.5 * (-f64::from(years_apart) / 10.0).exp();
        let by_genre = if whole > 0.0 {
            0.6 * time * sum / whole
        } else {
            0.0
        };
        let sessions = together.get(&song.identity).copied().unwrap_or(0);
        let by_session = 0.15 * f64::from(sessions.min(4));
        let by_friend = if friend.is_some() { 0.5 } else { 0.0 };
        let score = by_genre + by_session + by_friend;
        if score < ALIKE {
            return None;
        }
        // The strongest of the three.
        let reason = match shared {
            _ if by_friend > by_genre.max(by_session) => {
                Reason::SharesArtist(library.artist_name(friend.copied().unwrap_or(seed)))
            }

            Some((id, _)) if by_genre >= by_session => Reason::SharesGenre(library.genre_name(id)),
            _ => Reason::HeardTogether { sessions },
        };
        Some((song, reason, score))
    });
    let lots = lots(library, kind);
    let liked = |song: &Song| 1.0 + library.liking(song).clamp(0.0, 2.0);
    let alike: Vec<Pick<'_>> = lots
        .draw(
            alike,
            |found| found.0.identity,
            |found| found.2.powi(3) * liked(found.0),
        )
        .into_iter()
        .map(|(song, reason, _)| (song, reason))
        .collect();
    let own = lots.draw(own, |song| song.identity, |song| liked(song));
    let own = own.into_iter().take(OWN);
    let mut picks: Vec<Pick<'_>> = own
        .map(|song| (song, Reason::SharesArtist(name.clone())))
        .collect();
    let missing = SONGS - picks.len();
    picks.extend(take(
        &alike,
        lead_of,
        PER_ARTIST,
        LEAST_DRAWN.saturating_sub(picks.len()),
        missing,
    ));
    let mut mixed = lots.draw(picks, |pick| pick.0.identity, |_| 1.0);
    // It opens with the artist, so that it is heard at once what it is about.
    if let Some(first) = mixed.iter().position(|pick| pick.0.artists.contains(&seed)) {
        mixed[..=first].rotate_right(1);
    }
    mix(kind, name, spread(mixed, lead_of), LEAST_DRAWN)
}

/// In how many sessions each song was heard together with one of these.
fn together(library: &Library, own: &[&Song]) -> HashMap<i64, u32> {
    let own: HashSet<i64> = own.iter().map(|song| song.identity).collect();
    let with: HashSet<i64> = library
        .completions
        .iter()
        .filter(|play| own.contains(&play.identity))
        .map(|play| play.session)
        .collect();
    let pairs: HashSet<(i64, i64)> = library
        .completions
        .iter()
        .filter(|play| with.contains(&play.session))
        .map(|play| (play.session, play.identity))
        .collect();
    let mut counts = HashMap::new();
    for (_, identity) in pairs {
        *counts.entry(identity).or_default() += 1;
    }
    counts
}
