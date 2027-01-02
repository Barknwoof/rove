//! Tells when something in a folder of music changed.

use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use notify::event::{EventKind, ModifyKind};
use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};

/// Copying an album is many changes. They are told once, when the folder has been still this long.
const QUIET: Duration = Duration::from_secs(2);
/// Told at the latest after this long, so that a long download does not hide what is already there.
const AT_LATEST: Duration = Duration::from_secs(30);

/// Watching goes on until this is dropped.
pub struct Watch {
    /// Dropping it closes the channel, which ends the thread.
    _watcher: RecommendedWatcher,
}

/// Calls `changed`, on a thread of its own, after files under `root` were added, changed, moved or removed.
pub fn watch(root: &Path, mut changed: impl FnMut() + Send + 'static) -> std::io::Result<Watch> {
    let (tell, told) = channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // Reading a file is an event too, and reading is what follows a change: it must not count.
        let counts = event.is_ok_and(|event| {
            matches!(event.kind, EventKind::Create(_) | EventKind::Remove(_))
                || matches!(event.kind, EventKind::Modify(kind) if !matches!(kind, ModifyKind::Metadata(_)))
        });
        if counts {
            let _ = tell.send(());
        }
    })
    .map_err(std::io::Error::other)?;
    watcher
        .watch(root, RecursiveMode::Recursive)
        .map_err(std::io::Error::other)?;
    std::thread::Builder::new()
        .name("rove-watch".to_owned())
        .spawn(move || {
            while told.recv().is_ok() {
                if !settle(&told) {
                    return;
                }
                changed();
            }
        })?;
    Ok(Watch { _watcher: watcher })
}

/// Waits until no more is coming. `false` when watching has ended meanwhile.
fn settle(told: &Receiver<()>) -> bool {
    let start = Instant::now();
    while start.elapsed() < AT_LATEST {
        match told.recv_timeout(QUIET) {
            Ok(()) => {}
            Err(RecvTimeoutError::Timeout) => break,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
    true
}
