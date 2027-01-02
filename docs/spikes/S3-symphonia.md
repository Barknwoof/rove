# S3: does stock Symphonia 0.6.1 decode FLAC exactly

**Verdict for FLAC: yes, with one exception. For Opus, `opus-rs` does not pass the official vectors, so Rove uses libopus.**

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


## Opus
Run on 2026-12-30 against the official vectors of RFC 8251 (`opus_testvectors-rfc8251.tar.gz` from opus-codec.org),
scored with `opus_compare`, at 48 kHz, 16-bit, stereo and mono.

| Decoder | Result |
|---|---|
| `opus-rs` 0.1.42 | **Does not pass.** Vector 07 fails (stereo and mono; a stretch of about 0.2 s differs from libopus). Vectors 08 and 09 pass with low scores (7 and 43 in stereo). The other nine score 96 to 100. Its final range was right for every packet |
| libopus (built from the source in the `audiopus_sys` 0.2.2 crate) | All 12 pass in stereo and mono: 99.8 to 100 in stereo, 96 or more in mono |

**Verdict: Rove uses libopus**, as TD-007 says for this case, through `symphonia-adapter-libopus` and `opusic-sys`, which
build it from source with CMake. Both licences (MIT or Apache-2.0, BSD-3-Clause) allow an App Store release. The vectors
were not run through Rove's own Ogg reading; a test compares one file with what libopus alone makes of it.
