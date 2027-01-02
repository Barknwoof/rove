//! Turns an audio stream into integer samples and seeks to a given frame. For lossless formats both are exact.

use std::io::{Seek, SeekFrom};
use std::ops::RangeInclusive;
use std::panic::{AssertUnwindSafe, catch_unwind};

use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::RegisterableAudioDecoder as _;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::Timestamp;
use symphonia_adapter_libopus::OpusDecoder;

/// Why a stream cannot be decoded. No variant carries text from the file or a path.
#[derive(Clone, Copy, Debug, thiserror::Error, PartialEq, Eq)]
pub enum DecodeError {
    #[error("the format is not supported")]
    Unsupported,
    #[error("the file is damaged")]
    Corrupt,
    #[error("the file ends before its stated length")]
    Truncated,
    #[error("reading failed: {0:?}")]
    Read(std::io::ErrorKind),
    #[error("this position cannot be reached")]
    Seek,
}

impl From<Error> for DecodeError {
    fn from(error: Error) -> Self {
        match error {
            Error::IoError(error) => match error.kind() {
                std::io::ErrorKind::UnexpectedEof => Self::Truncated,
                kind => Self::Read(kind),
            },
            Error::Unsupported(_) => Self::Unsupported,
            Error::SeekError(_) => Self::Seek,
            _ => Self::Corrupt,
        }
    }
}

/// What the stream says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    pub sample_rate_hz: u32,
    pub channels: u16,
    pub bits_per_sample: u32,
    /// Frames in the whole stream, if the header states it.
    pub frames: Option<u64>,
}

/// Beyond these a header is wrong, and the rate would be divided by and decide how much memory is taken.
const SAMPLE_RATES: RangeInclusive<u32> = 1_000..=768_000;

/// What an Opus decoder needs of audio before a position to sound right there: 80 ms.
const OPUS_PREROLL: u64 = 3840;

pub struct Decoder {
    /// `None` only after a failed rewind.
    format: Option<Box<dyn FormatReader>>,
    codec: Box<dyn AudioDecoder>,
    track: u32,
    info: StreamInfo,
    /// Frames at the start of the stream that are not part of the audio and that the codec leaves in: Opus.
    delay: u64,
    /// How much before a position decoding must start.
    preroll: u64,
    /// A factor the header asks for, in Opus.
    gain: Option<f64>,
    /// The frame after the last one handed out.
    position: u64,
    /// Frames before this one are dropped, after a seek that landed early.
    target: u64,
    sought: bool,
    broken: bool,
    /// The reader has run out of packets.
    ended: bool,
}

impl Decoder {
    /// Reads the header. The source may be a file, a cache or a network stream.
    pub fn open(source: Box<dyn MediaSource>) -> Result<Self, DecodeError> {
        let stream = MediaSourceStream::new(source, Default::default());
        let format = probe(stream)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or(DecodeError::Unsupported)?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|params| params.audio())
            .ok_or(DecodeError::Unsupported)?;
        let channels = params.channels.as_ref().map(|channels| channels.count());
        let opus = (params.codec == CODEC_ID_OPUS).then(|| OpusHead::read(params));
        let delay = opus.map_or(0, |head| head.pre_skip);
        let info = StreamInfo {
            sample_rate_hz: params
                .sample_rate
                .filter(|rate| SAMPLE_RATES.contains(rate))
                .ok_or(DecodeError::Unsupported)?,
            channels: channels
                .and_then(|count| u16::try_from(count).ok())
                .filter(|count| *count > 0)
                .ok_or(DecodeError::Unsupported)?,
            // Lossy formats have no depth of their own; what they decode to is as fine as it gets.
            bits_per_sample: params.bits_per_sample.unwrap_or(32),
            frames: track.num_frames.map(|frames| frames.saturating_sub(delay)),
        };
        let mut options = AudioDecoderOptions::default();
        options.verify = true;
        let codec = if opus.is_some() {
            // Without the header, so that the adapter cuts nothing itself: it would do so only once, and not
            // again after going back to the start.
            let mut params = params.clone();
            params.extra_data = None;
            OpusDecoder::try_registry_new(&params, &options)?
        } else {
            symphonia::default::get_codecs().make_audio_decoder(params, &options)?
        };
        let track = track.id;
        Ok(Self {
            format: Some(format),
            codec,
            track,
            info,
            delay,
            preroll: if opus.is_some() { OPUS_PREROLL } else { 0 },
            gain: opus.and_then(|head| head.gain()),
            position: 0,
            target: 0,
            sought: false,
            broken: false,
            ended: false,
        })
    }

    pub fn info(&self) -> StreamInfo {
        self.info
    }

    /// The frame that the next block starts at.
    pub fn position(&self) -> u64 {
        self.position
    }

    /// Replaces `block` with the next interleaved samples and returns `false` at the end.
    ///
    /// Samples are left-justified in 32 bits, whatever the depth of the file, so no bit is lost.
    pub fn next_block(&mut self, block: &mut Vec<i32>) -> Result<bool, DecodeError> {
        loop {
            let format = self.format.as_mut().ok_or(DecodeError::Seek)?;
            let packet = match format.next_packet() {
                // A stream that does not say how long it is ends where its bytes do.
                Err(Error::IoError(error))
                    if self.info.frames.is_none()
                        && error.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    None
                }
                packet => packet?,
            };
            let Some(packet) = packet else {
                self.ended = true;
                block.clear();
                return match self.info.frames {
                    Some(frames) if self.position < frames => Err(DecodeError::Truncated),
                    _ => Ok(false),
                };
            };
            if packet.track_id != self.track {
                continue;
            }
            // Before zero lies what the encoder put in front of the audio. Most codecs have cut it off already.
            let start = packet.pts.get().saturating_sub_unsigned(self.delay);
            let start = if self.delay == 0 { start.max(0) } else { start };
            let end = start.saturating_add_unsigned(self.decode(&packet, block)? as u64);
            let target = i64::try_from(self.target).map_err(|_| DecodeError::Seek)?;
            if end <= target {
                continue;
            }
            let early = usize::try_from(target.saturating_sub(start)).unwrap_or(0);
            block.drain(..early * usize::from(self.info.channels));
            if let Some(gain) = self.gain {
                for sample in block.iter_mut() {
                    // A conversion that stops at full scale.
                    *sample = (f64::from(*sample) * gain) as i32;
                }
            }
            self.position = u64::try_from(end).map_err(|_| DecodeError::Corrupt)?;
            return Ok(true);
        }
    }

    /// Decodes one packet into `block` and returns its length in frames.
    ///
    /// Stock Symphonia 0.6.1 panics on some 32-bit stereo frames (spike S3), so a panic is turned into an error
    /// here. The decoder is not used again after one.
    fn decode(&mut self, packet: &Packet, block: &mut Vec<i32>) -> Result<usize, DecodeError> {
        if self.broken {
            return Err(DecodeError::Unsupported);
        }
        let codec = &mut self.codec;
        let decoded = catch_unwind(AssertUnwindSafe(|| {
            let audio = codec.decode(packet)?;
            audio.copy_to_vec_interleaved(block);
            Ok::<_, Error>(audio.frames())
        }));
        match decoded {
            Ok(frames) => Ok(frames?),
            Err(_) => {
                self.broken = true;
                block.clear();
                Err(DecodeError::Unsupported)
            }
        }
    }

    /// Goes back to the start of the source, so that a position can be reached by decoding up to it.
    fn rewind(&mut self) -> Result<(), DecodeError> {
        let format = self.format.take().ok_or(DecodeError::Seek)?;
        let mut stream = format.into_inner();
        stream
            .seek(SeekFrom::Start(0))
            .map_err(|_| DecodeError::Seek)?;
        self.format = Some(probe(stream)?);
        self.ended = false;
        Ok(())
    }

    /// Makes `frame` the first frame of the next block.
    pub fn seek(&mut self, frame: u64) -> Result<(), DecodeError> {
        let ts = frame
            .saturating_add(self.delay)
            .saturating_sub(self.preroll);
        let ts = i64::try_from(ts).map_err(|_| DecodeError::Seek)?;
        if self.info.frames.is_some_and(|frames| frame >= frames) {
            return Err(DecodeError::Seek);
        }
        let to = SeekTo::Timestamp {
            ts: Timestamp::new(ts),
            track_id: self.track,
        };
        // The MP4 reader of Symphonia 0.6.1 cannot be used again once it has run out, so it is made anew.
        if self.ended {
            self.rewind()?;
        }
        let format = self.format.as_mut().ok_or(DecodeError::Seek)?;
        // The FLAC reader of Symphonia 0.6.1 can run past the end of a short file while it searches (spike S3).
        // Decoding up to the position is slower but exact.
        if format.seek(SeekMode::Accurate, to).is_err() {
            self.rewind()?;
        }
        self.codec.reset();
        self.position = frame;
        self.target = frame;
        self.sought = true;
        Ok(())
    }

    /// Call at the end of the stream: whether the decoded audio matches the checksum in the file.
    ///
    /// `None` if the file holds no checksum, or after a seek, when not all of it was decoded.
    pub fn finish(mut self) -> Option<bool> {
        let result = self.codec.finalize();
        if self.sought || self.broken {
            None
        } else {
            result.verify_ok
        }
    }
}

/// What the header of an Opus stream adds to the codec parameters.
#[derive(Clone, Copy)]
struct OpusHead {
    pre_skip: u64,
    /// In 1/256 dB.
    output_gain: i16,
}

impl OpusHead {
    fn read(params: &AudioCodecParameters) -> Self {
        let head = params.extra_data.as_deref().unwrap_or_default();
        let two = |at: usize| {
            head.get(at..at + 2)
                .and_then(|bytes| <[u8; 2]>::try_from(bytes).ok())
                .unwrap_or_default()
        };
        Self {
            pre_skip: u64::from(u16::from_le_bytes(two(10))),
            output_gain: i16::from_le_bytes(two(16)),
        }
    }

    fn gain(self) -> Option<f64> {
        (self.output_gain != 0).then(|| 10_f64.powf(f64::from(self.output_gain) / (256.0 * 20.0)))
    }
}

fn probe<'s>(stream: MediaSourceStream<'s>) -> Result<Box<dyn FormatReader + 's>, DecodeError> {
    Ok(symphonia::default::get_probe().probe(
        &Hint::new(),
        stream,
        FormatOptions::default(),
        MetadataOptions::default(),
    )?)
}
