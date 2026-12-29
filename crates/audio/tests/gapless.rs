//! Exit test of Phase 2: a continuous signal split into two FLAC files joins with no sample added, lost or changed.

#![allow(clippy::unwrap_used)]

use std::fs::File;
use std::path::PathBuf;

use rove_audio::{Decoder, Sequence, Step};

fn open(name: &str) -> Decoder {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    Decoder::open(Box::new(File::open(path).unwrap())).unwrap()
}

/// Plays the sequence to its end and returns the samples and the steps that were not plain blocks.
fn play(sequence: &mut Sequence) -> (Vec<i32>, Vec<(usize, Step)>) {
    let (mut samples, mut steps) = (Vec::new(), Vec::new());
    let mut block = Vec::new();
    loop {
        let step = sequence.next_block(&mut block).unwrap();
        if step != Step::Block {
            steps.push((samples.len(), step));
        }
        samples.extend_from_slice(&block);
        if step == Step::End {
            return (samples, steps);
        }
    }
}

#[test]
fn a_split_signal_joins_exactly() {
    // The whole signal, from the file that holds it uncut.
    let (whole, _) = play(&mut Sequence::new(open("flac-16-2-44100.flac")));
    let mut sequence = Sequence::new(open("joined/first.flac"));
    sequence.queue(Some(open("joined/second.flac")));
    let (joined, steps) = play(&mut sequence);
    assert_eq!(joined.len(), 6000 * 2);
    assert!(joined == whole);
    assert_eq!(steps, [(2501 * 2, Step::Joined), (6000 * 2, Step::End)]);
}

#[test]
fn another_format_is_announced_before_its_first_sample() {
    let mut sequence = Sequence::new(open("joined/first.flac"));
    sequence.queue(Some(open("flac-24-2-96000.flac")));
    let (samples, steps) = play(&mut sequence);
    assert_eq!(samples.len(), (2501 + 6000) * 2);
    let new = open("flac-24-2-96000.flac").info();
    assert_eq!(steps[0], (2501 * 2, Step::NewFormat(new)));
    assert_eq!(steps.len(), 2);
}

#[test]
fn what_follows_can_be_taken_back() {
    let mut sequence = Sequence::new(open("joined/first.flac"));
    sequence.queue(Some(open("joined/second.flac")));
    sequence.queue(None);
    let (samples, _) = play(&mut sequence);
    assert_eq!(samples.len(), 2501 * 2);
}
