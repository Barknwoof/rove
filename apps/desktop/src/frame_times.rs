//! Measurement for spike S2: one line on stderr per frame, `frame <start> <end>` in microseconds of the wall clock.
//!
//! Drawing ends before the buffers are swapped, so the time between two frames also matters. Only the OpenGL renderer
//! reports its frames; for the others use `SLINT_DEBUG_PERFORMANCE=refresh_lazy,console`.

use std::cell::Cell;
use std::time::{SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle as _, RenderingState};

use crate::ui::MainWindow;

pub fn record(window: &MainWindow) {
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
