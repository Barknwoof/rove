//! The only place where the desktop program touches the shared core.
//!
//! `rove-app` is not connected yet. To connect it, `Core` must hold its session and provide:
//! - the version, if the core reports its own; until then it is the version of this program,
//! - the number of music sources and whether the library is empty, so that `LibraryScreen` can replace the empty state,
//! - the stored theme and accent, and a command to store them (`Appearance.choose-theme`, `Tokens.accent-index`),
//! - its event listener, forwarded to the interface thread with `slint::invoke_from_event_loop`.

pub struct Core {
    version: &'static str,
}

impl Core {
    pub fn start() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    pub fn version(&self) -> &str {
        self.version
    }
}
