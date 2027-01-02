//! What a music file says about itself.

use std::fs::File;
use std::path::Path;

use symphonia::core::codecs::audio::AudioCodecId;
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_AAC, CODEC_ID_ALAC, CODEC_ID_FLAC, CODEC_ID_MP3, CODEC_ID_OPUS, CODEC_ID_VORBIS,
};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTag};

use crate::riff;

#[derive(Debug, Default)]
pub(crate) struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genres: Vec<String>,
    pub number: Option<u32>,
    pub disc: Option<u32>,
    pub year: Option<i32>,
    pub duration_ms: u64,
    pub codec: &'static str,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u16>,
    pub channels: Option<u16>,
}

/// The name of a codec that can be played. The sound in a file cannot be told from its ending: an `.ogg` file
/// may hold Vorbis or Opus.
fn codec(id: AudioCodecId) -> Option<&'static str> {
    Some(match id {
        CODEC_ID_AAC => "aac",
        CODEC_ID_ALAC => "alac",
        CODEC_ID_FLAC => "flac",
        CODEC_ID_MP3 => "mp3",
        CODEC_ID_OPUS => "opus",
        CODEC_ID_VORBIS => "vorbis",
        // Everything else that there is a decoder for here is plain samples, as in WAV.
        other
            if symphonia::default::get_codecs()
                .get_audio_decoder(other)
                .is_some() =>
        {
            "pcm"
        }
        _ => return None,
    })
}

/// The year a date starts with, as in `1999-04-01`.
fn year(date: &str) -> Option<i32> {
    date.get(..4)?.parse().ok().filter(|year| *year > 0)
}

fn text(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

impl Tags {
    fn take(&mut self, tag: &StandardTag) {
        match tag {
            StandardTag::TrackTitle(value) => self.title = text(value),
            // Several artists come as several tags.
            StandardTag::Artist(value) => {
                if let Some(value) = text(value) {
                    match &mut self.artist {
                        Some(all) => {
                            all.push_str(", ");
                            all.push_str(&value);
                        }
                        None => self.artist = Some(value),
                    }
                }
            }
            StandardTag::Album(value) => self.album = text(value),
            StandardTag::AlbumArtist(value) => self.album_artist = text(value),
            StandardTag::Genre(value) => self.genres.extend(text(value)),
            StandardTag::TrackNumber(value) => self.number = u32::try_from(*value).ok(),
            StandardTag::DiscNumber(value) => self.disc = u32::try_from(*value).ok(),
            StandardTag::RecordingDate(value)
            | StandardTag::ReleaseDate(value)
            | StandardTag::ReleaseTime(value) => {
                self.year = self.year.or_else(|| year(value));
            }
            // Older MP3 files have only the year.
            StandardTag::RecordingYear(value) | StandardTag::ReleaseYear(value) => {
                self.year = self.year.or((*value > 0).then_some((*value).into()));
            }
            _ => {}
        }
    }

    fn take_riff(&mut self, name: [u8; 4], value: &str) {
        match &name {
            b"INAM" => self.title = text(value),
            b"IART" => self.artist = text(value),
            b"IPRD" => self.album = text(value),
            b"IGNR" => self.genres.extend(text(value)),
            // As in `3` or `3/12`.
            b"ITRK" | b"IPRT" => {
                let number = value.split('/').next().unwrap_or_default();
                self.number = number.trim().parse().ok().or(self.number);
            }
            b"ICRD" => self.year = year(value.trim()),
            _ => {}
        }
    }
}

/// How deep the samples of an ALAC stream are. Symphonia leaves this out, but its decoder settings say it: the sixth
/// byte, after two boxes of 12 bytes in old files.
fn alac_depth(settings: &[u8]) -> Option<u16> {
    let old = settings.get(4..8) == Some(b"frma");
    let depth = *settings.get(if old { 24 + 5 } else { 5 })?;
    matches!(depth, 16 | 20 | 24 | 32).then_some(depth.into())
}

/// `None` if the file is not audio that can be played.
pub(crate) fn read(path: &Path) -> Option<Tags> {
    let stream = MediaSourceStream::new(Box::new(File::open(path).ok()?), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .ok()?;
    let mut tags = Tags::default();
    let track = format.default_track(TrackType::Audio)?;
    let params = track.codec_params.as_ref()?.audio()?;
    tags.codec = codec(params.codec)?;
    tags.sample_rate_hz = params.sample_rate;
    tags.bit_depth = params
        .bits_per_sample
        .and_then(|bits| u16::try_from(bits).ok());
    if params.codec == CODEC_ID_ALAC && tags.bit_depth.is_none() {
        tags.bit_depth = params.extra_data.as_deref().and_then(alac_depth);
    }
    tags.channels = params
        .channels
        .as_ref()
        .and_then(|channels| u16::try_from(channels.count()).ok());
    // An Opus stream starts with samples that are not played, and its header says how many.
    let skipped = match (params.codec, params.extra_data.as_deref()) {
        (CODEC_ID_OPUS, Some(&[_, _, _, _, _, _, _, _, _, _, low, high, ..])) => {
            u64::from(u16::from_le_bytes([low, high]))
        }
        _ => 0,
    };
    if let (Some(frames), Some(rate @ 1..)) = (track.num_frames, params.sample_rate) {
        tags.duration_ms = frames.saturating_sub(skipped).saturating_mul(1000) / u64::from(rate);
    }
    if let Some(revision) = format.metadata().skip_to_latest() {
        for tag in &revision.media.tags {
            if let Some(standard) = &tag.std {
                tags.take(standard);
            }
        }
    }
    if tags.codec == "pcm" && tags.title.is_none() {
        for (name, value) in riff::info(path) {
            tags.take_riff(name, &value);
        }
    }
    Some(tags)
}

#[cfg(test)]
mod tests {
    use symphonia::core::meta::StandardTag;

    use super::{Tags, alac_depth, year};

    #[test]
    fn a_year_can_come_as_a_number_or_with_a_time() {
        for tag in [
            StandardTag::RecordingYear(1999),
            StandardTag::ReleaseYear(1999),
            StandardTag::ReleaseTime("1999-04-01T12:00".to_owned().into()),
        ] {
            let mut tags = Tags::default();
            tags.take(&tag);
            assert_eq!(tags.year, Some(1999), "{tag:?}");
        }
        let mut tags = Tags::default();
        tags.take(&StandardTag::RecordingYear(0));
        assert_eq!(tags.year, None);
    }

    #[test]
    fn a_year_is_the_start_of_a_date() {
        assert_eq!(year("1999-04-01"), Some(1999));
        assert_eq!(year("2004"), Some(2004));
        assert_eq!(year("April"), None);
        assert_eq!(year("99"), None);
    }

    #[test]
    fn alac_settings_give_the_depth_in_both_forms() {
        let new = [0, 0, 16, 0, 0, 24, 40, 10, 14, 2];
        assert_eq!(alac_depth(&new), Some(24));
        let old = [b"\0\0\0\x0cfrmaalac\0\0\0\x24alac\0\0\0\0".as_slice(), &new].concat();
        assert_eq!(alac_depth(&old), Some(24));
        assert_eq!(alac_depth(&new[..4]), None);
    }
}
