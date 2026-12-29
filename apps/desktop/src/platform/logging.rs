//! The log file: one per day, the last seven kept.

use std::path::Path;

use tracing::{Metadata, Subscriber};
use tracing_appender::rolling::{InitError, RollingFileAppender, Rotation};
use tracing_subscriber::filter::{LevelFilter, filter_fn};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::{Layer as _, SubscriberExt as _};

const DAYS_KEPT: usize = 7;

/// Starts writing what Rove's own crates log to a file in `folder`.
///
/// Lines are written at once instead of by a helper thread, so that the last ones before a crash are in the file.
pub fn start_logging(folder: &Path) -> Result<(), InitError> {
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("rove")
        .filename_suffix("log")
        .max_log_files(DAYS_KEPT)
        .build(folder)?;
    // It fails only when there is a subscriber already, which then stays.
    let _ = tracing::subscriber::set_global_default(subscriber(file));
    Ok(())
}

fn subscriber<W>(writer: W) -> impl Subscriber + Send + Sync
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let lines = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(writer)
        .with_filter(filter_fn(is_ours))
        .with_filter(LevelFilter::INFO);
    tracing_subscriber::registry().with(lines)
}

/// Everything else is left out. HTTP libraries log host names and whole addresses, which `rove-net` is careful not to do.
fn is_ours(metadata: &Metadata<'_>) -> bool {
    metadata.target().starts_with("rove_")
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Memory {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn only_our_own_crates_reach_the_log() {
        let memory = Memory::default();
        let writer = memory.clone();
        tracing::subscriber::with_default(subscriber(move || writer.clone()), || {
            tracing::info!(target: "rove_net::client", "kept-1");
            tracing::error!("kept-2 from this crate");
            tracing::error!(target: "reqwest::connect", "canary.example.org");
            tracing::error!(target: "hyper_util::client::legacy", "canary.example.org");
            tracing::error!(target: "rustls::client", "canary.example.org");
            tracing::error!(target: "rover", "canary.example.org");
            tracing::debug!(target: "rove_net::client", "canary: too detailed");
            let span =
                tracing::error_span!(target: "hyper::proto", "canary", host = "canary.example.org");
            span.in_scope(|| tracing::info!(target: "rove_app", "kept-3"));
        });
        let text = String::from_utf8(memory.0.lock().unwrap().clone()).unwrap();
        for kept in ["kept-1", "kept-2", "kept-3"] {
            assert!(text.contains(kept), "{text}");
        }
        assert!(!text.contains("canary"), "{text}");
    }

    #[test]
    fn a_file_is_made_in_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        start_logging(folder.path()).unwrap();
        let mut files = std::fs::read_dir(folder.path()).unwrap();
        let name = files.next().unwrap().unwrap().file_name();
        let name = name.to_str().unwrap();
        assert!(
            name.starts_with("rove.") && name.ends_with(".log"),
            "{name}"
        );
    }
}
