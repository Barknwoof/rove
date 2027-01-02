//! Plays files in order, to try the engine before the app has a player: `cargo run --release -p rove-desktop
//! --example play -- one.flac two.flac`. With `--match-track` first, the device follows each track's sample rate.

#![allow(clippy::print_stdout)]

use std::fs::File;
use std::path::PathBuf;
use std::time::SystemTime;

use rove_audio::{MediaSource, RateChange};
use rove_engine::{Command, Engine, Event};
use rove_output::DesktopOutput;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let match_track = files
        .first()
        .is_some_and(|first| first.as_os_str() == "--match-track");
    if match_track {
        files.remove(0);
    }
    if files.is_empty() {
        return Err("name one or more FLAC files".into());
    }
    let opener = |path: &PathBuf| -> std::io::Result<Box<dyn MediaSource>> {
        Ok(Box::new(File::open(path)?))
    };
    let (engine, told) = Engine::start(
        Box::new(DesktopOutput::default()),
        Box::new(opener),
        Box::new(SystemTime::now),
    )?;
    if match_track {
        engine.send(Command::SetRateChange(RateChange::MatchTrack));
    }
    engine.send(Command::Play {
        items: files.clone(),
        start: 0,
    });
    // Entries are numbered from 1 in the order given.
    let name = |entry: u64| {
        usize::try_from(entry - 1)
            .ok()
            .and_then(|at| files.get(at))
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    for event in told.events {
        match event {
            Event::Started(entry) => println!("playing {}", name(entry)),
            Event::Failed(entry, error) => println!("cannot play {}: {error}", name(entry)),
            Event::OutputFailed(error) => return Err(error.into()),
            Event::DeviceLost => return Err("the sound device has gone".into()),
            Event::Resampling { from_hz, to_hz } => {
                println!("resampling {from_hz} Hz to {to_hz} Hz");
            }
            Event::Ended => break,
            Event::SourceLost(entry, error) => {
                return Err(format!("{} cannot be reached: {error}", name(entry)).into());
            }
            Event::Loaded(_)
            | Event::Loading(_)
            | Event::Paused
            | Event::Resumed
            | Event::Stopped => {}
            Event::QueueChanged | Event::Waiting(_) => {}
        }
    }
    Ok(())
}
