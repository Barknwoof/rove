//! A track on a server, read as if it were a file.
//!
//! A task on the async runtime fills a window of bytes around the place being read. The decoder reads from the window
//! and waits only while the window has nothing for it. The player asks [`Buffer`] first, so that it does not wait
//! while it plays. After a fault the task goes on from the first missing byte, with growing pauses.

use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rove_audio::MediaSource;
use rove_provider::{ByteStream, ErrorKind, Fut, ProviderError, StreamStart};
use tokio::runtime::Handle;
use tokio::sync::Notify;

/// How far to read ahead. About five minutes of CD quality, and half a minute of the densest files.
const AHEAD: u64 = 32 * 1024 * 1024;
/// What is kept behind the place being read, for short steps back.
const BEHIND: u64 = 4 * 1024 * 1024;
const CHUNK: usize = 64 * 1024;
/// A jump no further than this past the window is waited for, because a new request takes longer.
const NEAR: u64 = 256 * 1024;
/// How far before a new place to begin. A search for a moment in the track ends with short steps back.
const LEAD: u64 = 1024 * 1024;
/// Enough to decode the next blocks without waiting.
const LOW: u64 = 256 * 1024;
/// What must be there before playing goes on after the window ran out, so that it does not stutter.
const ENOUGH: u64 = 1024 * 1024;
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(15);
/// The longest wait of one read. The network has its own limits, so this only ends what hangs.
const PATIENCE: Duration = Duration::from_secs(60);

/// Opens the stored file of one track. Any byte can be asked for; the stream says where it really begins.
pub trait Fetch: Send + Sync {
    fn open(&self, start: u64) -> Fut<'_, Box<dyn ByteStream>>;
}

#[derive(Default)]
struct State {
    window: VecDeque<u8>,
    /// Where in the file the window begins.
    start: u64,
    /// Where the decoder reads next.
    read: u64,
    total: Option<u64>,
    opened: bool,
    /// The decoder went somewhere outside the window, which is now empty and begins near there.
    jumped: bool,
    /// Why nothing comes at the moment. Trying goes on.
    trouble: Option<ErrorKind>,
    /// Why nothing will come any more.
    failed: Option<ErrorKind>,
    closed: bool,
}

impl State {
    fn end(&self) -> u64 {
        self.start + self.window.len() as u64
    }

    fn ahead(&self) -> u64 {
        self.end().saturating_sub(self.read)
    }

    fn complete(&self) -> bool {
        self.total.is_some_and(|total| self.end() >= total)
    }

    fn full(&self) -> bool {
        self.ahead() + CHUNK as u64 > AHEAD
    }

    fn append(&mut self, bytes: &[u8]) {
        self.window.extend(bytes);
        let behind = self.read.min(self.end()).saturating_sub(self.start);
        // In larger steps, so that not every read moves the window.
        if behind > BEHIND + CHUNK as u64 {
            let surplus = behind - BEHIND;
            self.window.drain(..surplus as usize);
            self.start += surplus;
        }
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// For the decoder: there are new bytes, or there is a fault.
    changed: Condvar,
    /// For the task: there is room again, or another place is wanted.
    wake: Notify,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn close(&self) {
        self.state().closed = true;
        self.changed.notify_all();
        self.wake.notify_one();
    }

    /// Whether what the task is doing is no longer wanted.
    fn interrupted(&self) -> bool {
        let state = self.state();
        state.closed || state.jumped
    }

    /// Runs `work` unless it is interrupted.
    async fn unless_interrupted<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let mut work = std::pin::pin!(work);
        loop {
            tokio::select! {
                biased;
                result = &mut work => return Some(result),
                () = self.wake.notified() => if self.interrupted() {
                    return None;
                },
            }
        }
    }

    fn trouble(&self, kind: ErrorKind) {
        self.state().trouble = Some(kind);
        self.changed.notify_all();
    }

    fn fail(&self, kind: ErrorKind) {
        self.state().failed = Some(kind);
        self.changed.notify_all();
    }
}

/// What of a track has arrived.
#[derive(Clone)]
pub(crate) struct Buffer(Arc<Shared>);

impl Buffer {
    /// Whether the next blocks can be decoded without waiting. After it ran out, more is asked for.
    pub fn ready(&self, after_running_out: bool) -> bool {
        let state = self.0.state();
        let wanted = if after_running_out { ENOUGH } else { LOW };
        state.complete() || state.failed.is_some() || state.closed || state.ahead() >= wanted
    }

    /// Whether nothing more is fetched for now, so that the next track can have the connection.
    pub fn settled(&self) -> bool {
        let state = self.0.state();
        state.complete() || state.full() || state.failed.is_some()
    }

    pub fn trouble(&self) -> Option<io::ErrorKind> {
        let state = self.0.state();
        state.failed.or(state.trouble).map(io_kind)
    }

    pub fn close(&self) {
        self.0.close();
    }
}

/// The track as the decoder sees it. Dropping it ends the download.
pub struct RemoteSource {
    shared: Arc<Shared>,
}

impl RemoteSource {
    /// Starts fetching from the beginning. Does not wait for anything.
    pub fn start(fetch: Arc<dyn Fetch>, runtime: &Handle) -> Self {
        let shared = Arc::new(Shared::default());
        runtime.spawn(load(Arc::clone(&shared), fetch));
        Self { shared }
    }

    pub(crate) fn buffer(&self) -> Buffer {
        Buffer(Arc::clone(&self.shared))
    }

    /// Waits for the first answer, which says how long the file is.
    pub(crate) fn connect(&self) -> io::Result<()> {
        self.wait(|state| state.opened.then_some(()))
    }

    fn wait<T>(&self, mut look: impl FnMut(&mut State) -> Option<T>) -> io::Result<T> {
        let mut state = self.shared.state();
        loop {
            if let Some(found) = look(&mut state) {
                return Ok(found);
            }
            if state.closed {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            if let Some(kind) = state.failed.or(state.trouble) {
                return Err(io_kind(kind).into());
            }
            let (next, timeout) = self
                .shared
                .changed
                .wait_timeout(state, PATIENCE)
                .unwrap_or_else(PoisonError::into_inner);
            state = next;
            if timeout.timed_out() {
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
    }
}

impl Drop for RemoteSource {
    fn drop(&mut self) {
        self.shared.close();
    }
}

impl Read for RemoteSource {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if into.is_empty() {
            return Ok(0);
        }
        let (count, room) = self.wait(|state| {
            if state.total.is_some_and(|total| state.read >= total) {
                return Some((0, false));
            }
            if state.ahead() == 0 {
                return None;
            }
            let was_full = state.full();
            let from = (state.read - state.start) as usize;
            let count = into.len().min(state.window.len() - from);
            for (to, byte) in into.iter_mut().zip(state.window.range(from..from + count)) {
                *to = *byte;
            }
            state.read += count as u64;
            Some((count, was_full && !state.full()))
        })?;
        if room {
            self.shared.wake.notify_one();
        }
        Ok(count)
    }
}

impl Seek for RemoteSource {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let mut state = self.shared.state();
        let to = match to {
            SeekFrom::Start(to) => Some(to),
            SeekFrom::Current(by) => state.read.checked_add_signed(by),
            SeekFrom::End(by) => state.total.and_then(|total| total.checked_add_signed(by)),
        };
        let to = to.ok_or(io::ErrorKind::InvalidInput)?;
        let past_the_end = state.total.is_some_and(|total| to >= total);
        if !past_the_end && !(state.start..=state.end() + NEAR).contains(&to) {
            state.window.clear();
            state.start = to.saturating_sub(LEAD);
            state.jumped = true;
            // The new place is asked for at once, and that tells anew.
            state.trouble = None;
        }
        state.read = to;
        drop(state);
        self.shared.wake.notify_one();
        Ok(to)
    }
}

impl MediaSource for RemoteSource {
    fn is_seekable(&self) -> bool {
        self.shared.state().total.is_some()
    }

    fn byte_len(&self) -> Option<u64> {
        self.shared.state().total
    }
}

/// Also tells a source that does not answer from a file that is at fault (see [`is_source_trouble`]).
fn io_kind(kind: ErrorKind) -> io::ErrorKind {
    match kind {
        ErrorKind::Offline => io::ErrorKind::NetworkUnreachable,
        ErrorKind::Timeout => io::ErrorKind::TimedOut,
        ErrorKind::ServerFault | ErrorKind::RateLimited => io::ErrorKind::ResourceBusy,
        ErrorKind::Tls | ErrorKind::AuthRejected | ErrorKind::AuthLockedOut => {
            io::ErrorKind::ConnectionRefused
        }
        ErrorKind::NotPermitted => io::ErrorKind::PermissionDenied,
        ErrorKind::NotFound => io::ErrorKind::NotFound,
        ErrorKind::Unsupported => io::ErrorKind::Unsupported,
        ErrorKind::BadResponse => io::ErrorKind::InvalidData,
        ErrorKind::Cancelled => io::ErrorKind::BrokenPipe,
    }
}

/// Whether every track of the source would fail in the same way, so that going on to the next one is no use.
pub(crate) fn is_source_trouble(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::NetworkUnreachable
            | io::ErrorKind::TimedOut
            | io::ErrorKind::ResourceBusy
            | io::ErrorKind::ConnectionRefused
    )
}

/// A stream, and how many bytes of it lie before the place that was asked for.
struct Opened {
    stream: Box<dyn ByteStream>,
    surplus: u64,
}

async fn load(shared: Arc<Shared>, fetch: Arc<dyn Fetch>) {
    let mut chunk = vec![0; CHUNK];
    let mut stream: Option<Opened> = None;
    let mut pause = FIRST_PAUSE;
    loop {
        let at = {
            let mut state = shared.state();
            if state.closed {
                return;
            }
            if state.jumped {
                state.jumped = false;
                stream = None;
            }
            (!state.complete() && !state.full()).then(|| state.end())
        };
        let Some(at) = at else {
            shared.wake.notified().await;
            continue;
        };
        let step = async {
            match &mut stream {
                None => {
                    stream = Some(open(&shared, &*fetch, at).await?);
                    Ok(())
                }
                Some(opened) => fill(&shared, opened, &mut chunk).await,
            }
        };
        match shared.unless_interrupted(step).await {
            None => {}
            Some(Ok(())) => {
                // Only bytes count: a server may accept every request and then break off.
                if shared.state().end() > at {
                    pause = FIRST_PAUSE;
                }
            }
            Some(Err(error)) if error.kind.is_retryable() => {
                // A connection that breaks is replaced at once. If that fails too, it is a fault.
                let broke_off = stream.take().is_some() && pause == FIRST_PAUSE;
                if !broke_off {
                    shared.trouble(error.kind);
                }
                let wait = error.retry_after.unwrap_or(pause).max(pause);
                pause = (pause * 2).min(LONGEST_PAUSE);
                if !broke_off {
                    shared.unless_interrupted(tokio::time::sleep(wait)).await;
                }
            }
            Some(Err(error)) => {
                shared.fail(error.kind);
                return;
            }
        }
    }
}

async fn open(shared: &Shared, fetch: &dyn Fetch, at: u64) -> Result<Opened, ProviderError> {
    let stream = fetch.open(at).await?;
    let info = stream.info();
    let start = match info.start {
        StreamStart::Byte(start) => start,
        StreamStart::TimeMs(0) => 0,
        StreamStart::TimeMs(_) => return Err(ErrorKind::BadResponse.into()),
    };
    // A server that ignores the place sends everything.
    let surplus = at.checked_sub(start).ok_or(ErrorKind::BadResponse)?;
    let mut state = shared.state();
    if state.opened && info.total_bytes != state.total {
        // Another file is there now, so what was read does not fit.
        return Err(ErrorKind::BadResponse.into());
    }
    state.total = info.total_bytes;
    state.opened = true;
    drop(state);
    shared.changed.notify_all();
    Ok(Opened { stream, surplus })
}

async fn fill(shared: &Shared, opened: &mut Opened, chunk: &mut [u8]) -> Result<(), ProviderError> {
    let count = opened.stream.read(chunk).await?;
    let skipped = opened.surplus.min(count as u64);
    opened.surplus -= skipped;
    let mut state = shared.state();
    if state.jumped {
        return Ok(());
    }
    if count == 0 {
        let end = state.end();
        if *state.total.get_or_insert(end) > end {
            return Err(ErrorKind::BadResponse.into());
        }
    }
    state.append(&chunk[skipped as usize..count]);
    state.trouble = None;
    drop(state);
    shared.changed.notify_all();
    Ok(())
}
