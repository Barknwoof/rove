#!/usr/bin/env python3
"""Writes the FLAC files that crates/audio/tests/flac.rs decodes. Needs the `flac` and `ffmpeg` programs.

The signal is made of integers only, and the test makes the same one, so no expected audio is stored.
"""

import pathlib
import subprocess

OUT = pathlib.Path(__file__).resolve().parents[2] / "crates/audio/tests/fixtures"
FRAMES = 6000

# (encoder, bits, channels, rate). The test reads all four from the file name.
CASES = [
    ("flac", 8, 2, 44100),
    ("flac", 16, 1, 44100),
    ("flac", 16, 2, 44100),
    ("flac", 16, 6, 48000),
    ("flac", 24, 1, 88200),
    ("flac", 24, 2, 96000),
    ("flac", 24, 6, 192000),
    ("flac", 32, 1, 176400),
    ("flac", 32, 2, 192000),
    ("flac", 32, 6, 48000),
    ("ffmpeg", 16, 2, 48000),
    ("ffmpeg", 24, 2, 176400),
    ("ffmpeg", 32, 2, 96000),
]


def signal(bits, channels):
    """Silence, then a triangle wave with a little noise, then full-scale noise. Channels stay close to each other."""
    low, high = -(1 << (bits - 1)), (1 << (bits - 1)) - 1
    state = 1
    samples = []
    for frame in range(FRAMES):
        state = (state * 1103515245 + 12345) % (1 << 31)
        noise = state >> 7
        if frame < 1000:
            base = 0
        elif frame < 4500:
            phase = frame % 200
            base = (phase if phase < 100 else 200 - phase) * (high // 128) - high // 3
        else:
            base = ((state << 1) % (1 << bits)) + low
        for channel in range(channels):
            wobble = 0 if frame < 1000 else (noise >> (channel % 3)) % 7 - 3
            samples.append(max(low, min(high, base + wobble * (channel + 1))))
    return samples


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for encoder, bits, channels, rate in CASES:
        width = bits // 8
        raw = b"".join(s.to_bytes(width, "little", signed=True) for s in signal(bits, channels))
        target = OUT / f"{encoder}-{bits}-{channels}-{rate}.flac"
        if encoder == "flac":
            command = ["flac", "--silent", "--force", "-8", "--force-raw-format", "--endian=little",
                       "--sign=signed", f"--bps={bits}", f"--channels={channels}", f"--sample-rate={rate}",
                       "-o", str(target), "-"]
        else:
            pcm = f"s{bits}le"
            command = ["ffmpeg", "-loglevel", "error", "-y", "-f", pcm, "-ar", str(rate), "-ac", str(channels),
                       "-i", "-", "-strict", "experimental"]
            if bits > 16:
                command += ["-sample_fmt", "s32", "-bits_per_raw_sample", str(bits)]
            command += [str(target)]
        subprocess.run(command, input=raw, check=True)
        print(target.name, target.stat().st_size)
    joined()


def joined():
    """One 16-bit stereo signal cut into two files, for crates/audio/tests/gapless.rs. The cut is inside the tone."""
    samples = signal(16, 2)
    cut = 2501
    (OUT / "joined").mkdir(exist_ok=True)
    for name, part in (("first", samples[: cut * 2]), ("second", samples[cut * 2 :])):
        raw = b"".join(s.to_bytes(2, "little", signed=True) for s in part)
        subprocess.run(["flac", "--silent", "--force", "-8", "--force-raw-format", "--endian=little", "--sign=signed",
                        "--bps=16", "--channels=2", "--sample-rate=44100", "-o", str(OUT / "joined" / f"{name}.flac"),
                        "-"], input=raw, check=True)


if __name__ == "__main__":
    main()
