//! Rate conversion and the reduction to 16 bits.

#![allow(clippy::unwrap_used)]

use std::f64::consts::TAU;

use rove_audio::{Dither, Resampler};

const HALF: f64 = 1_073_741_824.0;

fn tone(rate: u32, frames: usize, shift: f64) -> Vec<i32> {
    (0..frames)
        .flat_map(|frame| {
            let value = (TAU * 1000.0 * (frame as f64 + shift) / f64::from(rate)).sin() * HALF;
            [value as i32, -value as i32]
        })
        .collect()
}

fn convert(from: u32, to: u32, input: &[i32], block: usize) -> Vec<i32> {
    let mut resampler = Resampler::new(from, to, 2).unwrap();
    let mut out = Vec::new();
    for part in input.chunks(block * 2) {
        resampler.push(part, &mut out).unwrap();
    }
    resampler.finish(&mut out).unwrap();
    out
}

#[test]
fn a_tone_keeps_its_pitch_level_and_place() {
    // The third value is what is left of the filter's delay: half a sample for 96 to 44.1 kHz.
    for (from, to, shift) in [
        (44_100, 48_000, 0.0),
        (96_000, 44_100, -0.5),
        (192_000, 48_000, 0.0),
    ] {
        let frames = from as usize / 2;
        let out = convert(from, to, &tone(from, frames, 0.0), 4096);
        let expected = (frames as u64 * u64::from(to)).div_ceil(u64::from(from)) as usize;
        assert_eq!(out.len(), expected * 2, "{from} to {to}");
        let wanted = tone(to, expected, shift);
        // Away from the two ends, where the signal starts and stops abruptly.
        let worst = (2000..out.len() - 2000)
            .map(|at| (f64::from(out[at]) - f64::from(wanted[at])).abs() / HALF)
            .fold(0.0, f64::max);
        assert!(worst < 0.001, "{from} to {to}: {worst}");
    }
}

#[test]
fn how_the_input_is_cut_makes_no_difference() {
    let input = tone(44_100, 10_000, 0.0);
    assert!(convert(44_100, 48_000, &input, 10_000) == convert(44_100, 48_000, &input, 333));
}

#[test]
fn dither_leaves_16_bit_audio_alone_and_averages_right_otherwise() {
    let mut dither = Dither::default();
    for value in [i16::MIN, -1, 0, 1, 1234, i16::MAX] {
        assert_eq!(dither.to_i16(i32::from(value) << 16), value);
    }
    // A quarter of a step above 100.
    let sample = (100 << 16) + 0x4000;
    let sum: f64 = (0..100_000).map(|_| f64::from(dither.to_i16(sample))).sum();
    assert!((sum / 100_000.0 - 100.25).abs() < 0.01, "{sum}");
    assert_eq!(dither.to_i16(i32::MAX), i16::MAX);
}
