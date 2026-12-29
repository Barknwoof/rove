//! Spike S3 and the exit test of Phase 2: decoded FLAC equals the samples that went into the encoder.
//!
//! The files come from `tools/fixtures/flac.py`, which makes the signal that `signal` makes here.

#![allow(clippy::unwrap_used)]

use std::io::Cursor;
use std::path::PathBuf;

use rove_audio::{DecodeError, Decoder};

const FRAMES: u64 = 6000;

/// Spike S3: stock Symphonia 0.6.1 panics on this file, which has 32-bit stereo frames with a 33-bit side channel.
const KNOWN_GAP: &str = "ffmpeg-32-2-96000.flac";

struct Case {
    name: String,
    bits: u32,
    channels: u16,
    rate: u32,
}

fn cases() -> Vec<Case> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut cases: Vec<Case> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        // `joined/` belongs to the gapless tests.
        .filter(|name| name.ends_with(".flac"))
        .map(|name| {
            let parts: Vec<&str> = name.strip_suffix(".flac").unwrap().split('-').collect();
            Case {
                bits: parts[1].parse().unwrap(),
                channels: parts[2].parse().unwrap(),
                rate: parts[3].parse().unwrap(),
                name,
            }
        })
        .collect();
    cases.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(cases.len(), 13);
    cases
}

fn bytes(name: &str) -> Vec<u8> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    std::fs::read(folder.join(name)).unwrap()
}

fn open(bytes: Vec<u8>) -> Result<Decoder, DecodeError> {
    Decoder::open(Box::new(Cursor::new(bytes)))
}

fn signal(bits: u32, channels: u16) -> Vec<i32> {
    let (low, high) = (-(1i64 << (bits - 1)), (1i64 << (bits - 1)) - 1);
    let mut state: i64 = 1;
    let mut samples = Vec::new();
    for frame in 0..FRAMES as i64 {
        state = (state * 1_103_515_245 + 12_345) % (1 << 31);
        let noise = state >> 7;
        let base = if frame < 1000 {
            0
        } else if frame < 4500 {
            let phase = frame % 200;
            let step = if phase < 100 { phase } else { 200 - phase };
            step * (high / 128) - high / 3
        } else {
            (state << 1) % (1 << bits) + low
        };
        for channel in 0..i64::from(channels) {
            let wobble = if frame < 1000 {
                0
            } else {
                (noise >> (channel % 3)) % 7 - 3
            };
            let sample = (base + wobble * (channel + 1)).clamp(low, high);
            samples.push((sample << (32 - bits)) as i32);
        }
    }
    samples
}

fn read_all(decoder: &mut Decoder) -> Result<Vec<i32>, DecodeError> {
    let mut all = Vec::new();
    let mut block = Vec::new();
    while decoder.next_block(&mut block)? {
        all.extend_from_slice(&block);
    }
    Ok(all)
}

#[test]
fn every_shape_decodes_to_the_exact_samples() {
    let mut wrong = Vec::new();
    for case in cases().into_iter().filter(|case| case.name != KNOWN_GAP) {
        let result = open(bytes(&case.name)).and_then(|mut decoder| {
            let info = decoder.info();
            assert_eq!(info.bits_per_sample, case.bits, "{}", case.name);
            assert_eq!(info.channels, case.channels, "{}", case.name);
            assert_eq!(info.sample_rate_hz, case.rate, "{}", case.name);
            assert_eq!(info.frames, Some(FRAMES), "{}", case.name);
            let samples = read_all(&mut decoder)?;
            Ok((samples, decoder.finish()))
        });
        match result {
            Ok((samples, Some(true))) if samples == signal(case.bits, case.channels) => {}
            Ok((samples, checksum)) => wrong.push(format!(
                "{}: {} samples, checksum {checksum:?}",
                case.name,
                samples.len()
            )),
            Err(error) => wrong.push(format!("{}: {error}", case.name)),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_seek_lands_on_the_exact_frame() {
    for case in cases().into_iter().filter(|case| case.name != KNOWN_GAP) {
        let expected = signal(case.bits, case.channels);
        let mut decoder = open(bytes(&case.name)).unwrap();
        let mut block = Vec::new();
        // Backwards too, and onto the first and last frame.
        for frame in [4999, 0, 4096, 1, FRAMES - 1, 2345] {
            decoder.seek(frame).unwrap();
            assert!(decoder.next_block(&mut block).unwrap(), "{}", case.name);
            let from = frame as usize * usize::from(case.channels);
            assert!(!block.is_empty(), "{} at {frame}", case.name);
            assert!(
                block == expected[from..from + block.len()],
                "{} at {frame}",
                case.name
            );
        }
        assert_eq!(
            decoder.seek(FRAMES),
            Err(DecodeError::Seek),
            "{}",
            case.name
        );
        assert_eq!(decoder.finish(), None, "{}", case.name);
    }
}

/// If this fails, the decoder has learnt the shape: move the file into the tests above.
#[test]
fn the_known_gap_is_an_error_and_not_a_crash() {
    let mut decoder = open(bytes(KNOWN_GAP)).unwrap();
    assert_eq!(read_all(&mut decoder), Err(DecodeError::Unsupported));
    assert_eq!(decoder.finish(), None);
}

#[test]
fn a_cut_file_is_an_error_and_not_a_short_song() {
    let mut cut = bytes("flac-16-2-44100.flac");
    cut.truncate(cut.len() / 2);
    let result = open(cut).and_then(|mut decoder| read_all(&mut decoder));
    assert!(
        matches!(result, Err(DecodeError::Truncated | DecodeError::Corrupt)),
        "{result:?}"
    );
}

#[test]
fn something_else_is_refused() {
    let result = open(b"not audio at all, only some text".repeat(200));
    assert!(result.is_err());
}
