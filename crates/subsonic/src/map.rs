//! From the server's words to Rove's records.

use rove_types::{
    Album, AlbumRef, Artist, ArtistCredit, ArtworkRef, AudioFormat, CreditRole, ItemKey, ItemKind,
    Playlist, Rating, ReplayGain, SourceId, Track,
};

use crate::time::parse_ms;
use crate::wire;

/// `None` if the server sent no id, because nothing can be done with the item then.
pub(crate) fn artist(source: &SourceId, from: wire::Artist) -> Option<Artist> {
    let key = ItemKey::new(source.clone(), ItemKind::Artist, from.id?);
    let name = from.name.unwrap_or_default();
    Some(Artist {
        sort_name: from.sort_name.filter(|sort| *sort != name),
        artist_mbid: from.music_brainz_id.and_then(mbid),
        artwork: artwork(source, from.cover_art),
        starred_ms: date(from.starred),
        rating: rating(from.user_rating),
        ..Artist::new(key, name)
    })
}

pub(crate) fn album(source: &SourceId, from: wire::Album) -> Option<Album> {
    let key = ItemKey::new(source.clone(), ItemKind::Album, from.id?);
    let title = from.name.unwrap_or_default();
    let types: Vec<_> = from
        .release_types
        .iter()
        .map(|t| t.to_lowercase())
        .collect();
    let credits = main_credits(source, from.artists, from.artist_id, from.artist.as_deref());
    let artist_text = from.display_artist.or(from.artist).unwrap_or_default();
    Some(Album {
        sort_title: from.sort_name.filter(|sort| *sort != title),
        credits,
        year: year(from.year),
        original_year: year(from.original_release_date.and_then(|date| date.year)),
        compilation: from.is_compilation || types.iter().any(|t| t == "compilation"),
        release_type: types.into_iter().find(|t| !t.is_empty()),
        label: from.record_labels.into_iter().find_map(|label| label.name),
        // The server counts the tracks it holds, not those of the release.
        track_total: None,
        release_mbid: from.music_brainz_id.and_then(mbid),
        artwork: artwork(source, from.cover_art),
        added_ms: date(from.created),
        starred_ms: date(from.starred),
        rating: rating(from.user_rating),
        ..Album::new(key, title, artist_text)
    })
}

/// `user` is the name of this account, if it is known.
pub(crate) fn playlist(
    source: &SourceId,
    user: Option<&str>,
    from: wire::Playlist,
) -> Option<Playlist> {
    let own = match (&from.owner, user) {
        (Some(owner), Some(user)) => owner.to_lowercase() == user.to_lowercase(),
        _ => true,
    };
    Some(Playlist {
        key: ItemKey::new(source.clone(), ItemKind::Playlist, from.id?),
        name: from.name.unwrap_or_default(),
        comment: from.comment,
        track_count: from.song_count.and_then(|count| count.try_into().ok()),
        updated_ms: date(from.changed),
        editable: from.readonly.map_or(own, |readonly| !readonly),
        artwork: artwork(source, from.cover_art),
    })
}

/// The same record can describe folders and videos, and nothing can be done with one without an id.
pub(crate) fn is_track(from: &wire::Song) -> bool {
    !from.is_dir && !from.is_video && from.id.is_some()
}

/// `None` if it is not [one](is_track).
pub(crate) fn track(source: &SourceId, from: wire::Song) -> Option<Track> {
    if !is_track(&from) {
        return None;
    }
    let key = ItemKey::new(source.clone(), ItemKind::Track, from.id?);
    let title = from.title.unwrap_or_default();
    let mut credits = main_credits(source, from.artists, from.artist_id, from.artist.as_deref());
    credits.extend(from.contributors.into_iter().filter_map(|contributor| {
        let role = role(&contributor.role?);
        credit(source, contributor.artist?, role)
    }));
    let album = from.album_id.map(|id| AlbumRef {
        key: ItemKey::new(source.clone(), ItemKind::Album, id),
        title: from.album.unwrap_or_default(),
    });
    let mut genres: Vec<_> = from.genres.into_iter().filter_map(|g| g.name).collect();
    if genres.is_empty() {
        genres.extend(from.genre);
    }
    let gain = from.replay_gain.unwrap_or_default();
    // A peak of zero would be a silent file. Some servers send it for "not known".
    let peak = |peak: Option<f64>| peak.filter(|peak| *peak > 0.0);
    Some(Track {
        sort_title: from.sort_name.filter(|sort| *sort != title),
        credits,
        album,
        disc: positive(from.disc_number).unwrap_or(1),
        number: positive(from.track),
        // `as` saturates, and turns a negative number into zero.
        duration_ms: (from.duration.unwrap_or(0.0) * 1000.0) as u64,
        year: year(from.year),
        format: AudioFormat {
            codec: from.suffix.as_deref().and_then(codec),
            bitrate_kbps: positive(from.bit_rate),
            sample_rate_hz: positive(from.sampling_rate),
            bit_depth: positive(from.bit_depth),
            channels: positive(from.channel_count),
            size_bytes: positive(from.size),
        },
        bpm: positive(from.bpm),
        replay_gain: ReplayGain {
            track_gain: gain.track_gain,
            track_peak: peak(gain.track_peak),
            album_gain: gain.album_gain,
            album_peak: peak(gain.album_peak),
        },
        genres,
        moods: from.moods.into_iter().filter(|m| !m.is_empty()).collect(),
        recording_mbid: from.music_brainz_id.and_then(mbid),
        // Navidrome makes up a path from the tags unless told otherwise, and does not say which.
        path: None,
        modified_ms: None,
        added_ms: date(from.created),
        starred_ms: date(from.starred),
        rating: rating(from.user_rating),
        ..Track::new(
            key,
            title,
            from.display_artist.or(from.artist).unwrap_or_default(),
        )
    })
}

/// OpenSubsonic servers list every artist, others name one.
fn main_credits(
    source: &SourceId,
    artists: Vec<wire::Artist>,
    id: Option<String>,
    name: Option<&str>,
) -> Vec<ArtistCredit> {
    let mut artists = artists;
    if artists.is_empty() {
        artists.push(wire::Artist {
            id,
            name: name.map(str::to_owned),
            ..wire::Artist::default()
        });
    }
    let main = |artist| credit(source, artist, CreditRole::Main);
    artists.into_iter().filter_map(main).collect()
}

fn credit(source: &SourceId, artist: wire::Artist, role: CreditRole) -> Option<ArtistCredit> {
    Some(ArtistCredit {
        key: artist
            .id
            .map(|id| ItemKey::new(source.clone(), ItemKind::Artist, id)),
        name: artist.name?,
        role,
    })
}

fn role(name: &str) -> CreditRole {
    match name.to_lowercase().as_str() {
        "composer" => CreditRole::Composer,
        "conductor" => CreditRole::Conductor,
        "lyricist" => CreditRole::Lyricist,
        "performer" => CreditRole::Performer,
        "producer" => CreditRole::Producer,
        "remixer" => CreditRole::Remixer,
        _ => CreditRole::Other,
    }
}

/// Only for endings that name one codec. An `.m4a` can hold AAC or ALAC, an `.ogg` Vorbis, Opus or
/// FLAC, and the server does not say which.
fn codec(suffix: &str) -> Option<String> {
    let suffix = suffix.to_lowercase();
    ["flac", "mp3", "opus", "aac", "ape", "wv", "mpc"]
        .contains(&&*suffix)
        .then_some(suffix)
}

fn artwork(source: &SourceId, id: Option<String>) -> Option<ArtworkRef> {
    Some(ArtworkRef {
        source: source.clone(),
        remote_id: id?.into(),
    })
}

/// Plays of different sources are joined by this id, so a tag with any other text in it must not pass.
fn mbid(text: String) -> Option<String> {
    let text = text.trim().to_lowercase();
    let well_formed = text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        });
    (well_formed && text.bytes().any(|byte| !matches!(byte, b'0' | b'-'))).then_some(text)
}

fn date(text: Option<String>) -> Option<i64> {
    parse_ms(&text?)
}

fn year(year: Option<i64>) -> Option<i32> {
    positive(year)
}

fn rating(stars: Option<i64>) -> Option<Rating> {
    Rating::new(u8::try_from(stars?).ok()?)
}

/// Servers send zero for "not known".
fn positive<T: TryFrom<i64>>(number: Option<i64>) -> Option<T> {
    T::try_from(number.filter(|number| *number > 0)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_mbids_pass() {
        let good = "B1A9C0E9-d987-4042-ae91-78d6a3267d69";
        assert_eq!(mbid(good.to_owned()), Some(good.to_lowercase()));
        for bad in [
            "",
            "unknown",
            "00000000-0000-0000-0000-000000000000",
            "b1a9c0e9-d987-4042-ae91-78d6a3267d6",
            "b1a9c0e9dd987-4042-ae91-78d6a3267d69",
            "b1a9c0e9-d987-4042-ae91-78d6a3267d6g",
        ] {
            assert_eq!(mbid(bad.to_owned()), None, "{bad}");
        }
    }

    #[test]
    fn numbers_out_of_range_are_dropped() {
        assert_eq!(positive::<u16>(Some(70_000)), None);
        assert_eq!(positive::<u32>(Some(-1)), None);
        assert_eq!(positive::<u32>(Some(0)), None);
        assert_eq!(rating(Some(300)), None);
    }
}
