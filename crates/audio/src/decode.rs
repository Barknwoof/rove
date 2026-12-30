//! Turns an audio stream into integer samples and seeks to a given frame. For lossless formats both are exact.

use std::io::{Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::Timestamp;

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

pub struct Decoder {
    /// `None` only after a failed rewind.
    format: Option<Box<dyn FormatReader>>,
    codec: Box<dyn AudioDecoder>,
    track: u32,
    info: StreamInfo,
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
        let info = StreamInfo {
            sample_rate_hz: params.sample_rate.ok_or(DecodeError::Unsupported)?,
            channels: channels
                .and_then(|count| u16::try_from(count).ok())
                .ok_or(DecodeError::Unsupported)?,
            // Lossy formats have no depth of their own; what they decode to is as fine as it gets.
            bits_per_sample: params.bits_per_sample.unwrap_or(32),
            frames: track.num_frames,
        };
        let mut options = AudioDecoderOptions::default();
        options.verify = true;
        let codec = symphonia::default::get_codecs().make_audio_decoder(params, &options)?;
        let track = track.id;
        Ok(Self {
            format: Some(format),
            codec,
            track,
            info,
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
            let Some(packet) = format.next_packet()? else {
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
            // Before zero lies what the encoder put in front of the audio, which the codec has cut off already.
            let start = u64::try_from(packet.pts.get()).unwrap_or(0);
            let end = self.decode(&packet, block)? as u64 + start;
            if end <= self.target {
                continue;
            }
            let early = self.target.saturating_sub(start) as usize;
            block.drain(..early * usize::from(self.info.channels));
            self.position = end;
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
        let ts = i64::try_from(frame).map_err(|_| DecodeError::Seek)?;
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

fn probe<'s>(stream: MediaSourceStream<'s>) -> Result<Box<dyn FormatReader + 's>, DecodeError> {
    Ok(symphonia::default::get_probe().probe(
        &Hint::new(),
        stream,
        FormatOptions::default(),
        MetadataOptions::default(),
    )?)
}
