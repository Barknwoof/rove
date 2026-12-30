//! The formats beside FLAC. Each sample is half a second of the same tone.

#![allow(clippy::unwrap_used)]

use std::fs::File;

use rove_audio::Decoder;

const FRAMES: usize = 22_050;

fn open(name: &str) -> Decoder {
    let path = format!(
        "{}/tests/fixtures/formats/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    Decoder::open(Box::new(File::open(path).unwrap())).unwrap()
}

/// The rest of the stream, both channels interleaved.
fn rest(decoder: &mut Decoder) -> Vec<i32> {
    let (mut all, mut block) = (Vec::new(), Vec::new());
    while decoder.next_block(&mut block).unwrap() {
        all.extend_from_slice(&block);
    }
    all
}

/// The mean difference between two stretches, as a share of full scale.
fn apart(a: &[i32], b: &[i32]) -> f64 {
    let sum: f64 = a
        .iter()
        .zip(b)
        .map(|(a, b)| (f64::from(*a) - f64::from(*b)).abs())
        .sum();
    sum / a.len().min(b.len()) as f64 / f64::from(i32::MAX)
}

#[test]
fn lossless_formats_give_the_samples_that_went_in() {
    let source = rest(&mut open("tone.wav"));
    assert_eq!(source.len(), FRAMES * 2);
    assert_eq!(rest(&mut open("alac.m4a")), source);
    assert_eq!(rest(&mut open("tone-24.wav")), source);
}

#[test]
fn lossy_formats_play_the_whole_tone() {
    let source = rest(&mut open("tone.wav"));
    // MP3 and Vorbis say how much the encoder added, and it is cut off.
    for name in ["tone.mp3", "tone.ogg"] {
        let decoded = rest(&mut open(name));
        assert_eq!(decoded.len(), source.len(), "{name}");
        assert!(apart(&decoded, &source) < 0.01, "{name}");
    }
    // Known gap: Symphonia 0.6.1 does not cut what an AAC encoder adds, so there is a little silence around it.
    let aac = rest(&mut open("tone.m4a"));
    let extra = aac.len() / 2 - FRAMES;
    assert!(extra < 3000, "{extra} frames more");
}

#[test]
fn seeking_lands_where_asked() {
    for name in [
        "tone.wav",
        "tone-24.wav",
        "alac.m4a",
        "tone.mp3",
        "tone.ogg",
        "tone.m4a",
    ] {
        let whole = rest(&mut open(name));
        // Once in the middle of reading and once after the end, which the MP4 reader needs care with.
        let mut early = open(name);
        let mut late = open(name);
        rest(&mut late);
        for decoder in [&mut early, &mut late] {
            decoder.seek(10_000).unwrap();
            assert_eq!(decoder.position(), 10_000);
            let tail = rest(decoder);
            // A lossy decoder needs a few blocks to find its feet again.
            let settled = 4096 * 2;
            let off = apart(&tail[settled..], &whole[10_000 * 2 + settled..]);
            let lossless = !matches!(name, "tone.mp3" | "tone.ogg" | "tone.m4a");
            assert!(off == 0.0 || (!lossless && off < 0.01), "{name}: {off}");
        }
    }
}
