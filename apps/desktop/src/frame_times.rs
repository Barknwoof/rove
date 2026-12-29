//! For measuring scrolling on a real device (docs/spikes/S2-slint.md). With `ROVE_FRAME_TIMES=1`, one line on stderr
//! per frame: `frame <start> <end>` in microseconds of the wall clock. Otherwise nothing is installed.
//!
//! Drawing ends before the buffers are swapped, so the time between two frames also matters. Only the OpenGL renderer
//! reports its frames; for the others use `SLINT_DEBUG_PERFORMANCE=refresh_lazy,console`.

use std::cell::Cell;
use std::ffi::OsStr;
use std::time::{SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle as _, RenderingState};

use crate::ui::MainWindow;

pub fn record_if_asked(window: &MainWindow) {
    if wanted(std::env::var_os("ROVE_FRAME_TIMES").as_deref()) {
        record(window);
    }
}

fn wanted(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| value == "1")
}

fn record(window: &MainWindow) {
    let start = Cell::new(0);
    let result = window
        .window()
        .set_rendering_notifier(move |state, _| match state {
            RenderingState::BeforeRendering => start.set(now()),
            RenderingState::AfterRendering => eprintln!("frame {} {}", start.get(), now()),
            _ => {}
        });
    if let Err(error) = result {
        eprintln!("no frame times: {error}");
    }
}

fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_micros())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_timed_only_when_asked() {
        assert!(wanted(Some(OsStr::new("1"))));
        assert!(!wanted(None));
        assert!(!wanted(Some(OsStr::new("0"))));
        assert!(!wanted(Some(OsStr::new(""))));
    }
}
