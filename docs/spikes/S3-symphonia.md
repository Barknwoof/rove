# S3: does stock Symphonia 0.6.1 decode FLAC exactly

**Verdict for FLAC: yes, with one exception. The Opus half of S3 is not done, so S3 is not closed.**

## Method
`tools/fixtures/flac.py` writes 13 files of 6,000 frames with the `flac` 1.4.3 and `ffmpeg` encoders: 8, 16, 24 and
32 bits, 1, 2 and 6 channels, 44.1 to 192 kHz. The signal is silence, a tone with a little noise, then full-scale
noise. `crates/audio/tests/flac.rs` makes the same signal and compares every decoded sample. It also checks the
MD5 sum in the file and seeks to chosen frames.

## Results
| Case | Result |
|---|---|
| 12 of 13 files | Every sample exact, checksum matches, seeks land on the exact frame |
| 32-bit stereo from `ffmpeg` (96 kHz) | **Panic** in `symphonia-core` (`bit_width <= u32::BITS`): the side channel needs 33 bits |
| Seeking in short files | Symphonia's search ran past the end and returned "unexpected end of file" |

A 32-bit stereo file from `flac` also uses a side channel and decoded exactly, because of the subframe types its
encoder chose. That does not show that every file from `flac` will.

## What `rove-audio` does about it
- A panic in the decoder becomes the error "the format is not supported". The test
  `the_known_gap_is_an_error_and_not_a_crash` fails once an upstream fix arrives.
- A failed seek goes back to the start and decodes up to the position. It is exact, and slower. A 30 s file at
  24-bit 96 kHz did not need it.

## Upstream
A web search on 2026-12-29 found no Symphonia issue for either fault. **Neither is reported yet.**

## Not covered
- `opus-rs` against the official Opus test vectors.

## Opus so far
On 2026-12-30, `opus-rs` 0.1.42 and libopus (through `ffmpeg`) decoded the same three generated files (stereo 128 kbit/s,
mono 32 kbit/s, mono speech 16 kbit/s, 3 s each, 151 packets) with no errors and 87 to 90 dB of signal against the
difference. That is a first look and not the pass the decision asks for: the official vectors are still to be run.
- The owner's own files, and block sizes or predictor shapes that neither encoder produced.
