//! Files of a server's tracks that are kept, so that they play without it.
//!
//! One file of each server is fetched at a time, because the music needs the connection as well. What was fetched of a
//! file stays when the work is cut off, and the rest follows later.

use std::collections::HashSet;
use std::fs::{self, File};
use std::future::Future;
use std::io::{Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rove_db::repo::downloads::{self, Kept, Progress, Waiting};
use rove_provider::{
    ByteStream, Playback, Provider, ProviderError, Quality, StreamRequest, StreamStart,
};
use rove_types::{ErrorKind, ItemKey, RoveError, SourceId};

use crate::folders::LOCAL;
use crate::lock;
use crate::session::Rove;

const FIRST_PAUSE: Duration = Duration::from_secs(5);
const LONGEST_PAUSE: Duration = Duration::from_secs(300);
/// What is written at once.
const PIECE: usize = 512 * 1024;
const UNFINISHED: &str = "part";

pub(crate) struct Downloads {
    folder: PathBuf,
    /// The sources that are being fetched from.
    busy: Mutex<HashSet<SourceId>>,
}

impl Downloads {
    pub(crate) fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            busy: Mutex::default(),
        }
    }

    fn folder_of(&self, source: &SourceId) -> PathBuf {
        self.folder.join(source.as_str())
    }

    fn file(&self, source: &SourceId, id: i64) -> PathBuf {
        self.folder_of(source).join(id.to_string())
    }

    /// To be called once nothing in the library points to the files.
    pub(crate) fn forget(&self, source: &SourceId) {
        remove(&self.folder_of(source), |folder| fs::remove_dir_all(folder));
    }

    fn delete(&self, source: &SourceId, id: i64) {
        let file = self.file(source, id);
        remove(&file.with_extension(UNFINISHED), |file| {
            fs::remove_file(file)
        });
        remove(&file, |file| fs::remove_file(file));
    }

    /// Deletes the files that are not in `known`, for example because deleting them failed before.
    fn sweep(&self, source: &SourceId, known: &[i64]) {
        for entry in fs::read_dir(self.folder_of(source))
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            let id = path
                .file_stem()
                .and_then(|name| name.to_str()?.parse().ok());
            if id.is_none_or(|id: i64| !known.contains(&id)) {
                remove(&path, |file| fs::remove_file(file));
            }
        }
    }
}

fn remove(path: &Path, how: impl FnOnce(&Path) -> std::io::Result<()>) {
    match how(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!(%error, "a download was not deleted");
        }
        Ok(()) | Err(_) => {}
    }
}

/// Why a file is not there yet.
enum Stop {
    /// The server cannot be reached. Later it may be.
    Later,
    /// Trying again by itself would not help, and the others would fare no better.
    GiveUp,
    /// This one file cannot be had.
    Skip(String),
}

impl From<ProviderError> for Stop {
    fn from(error: ProviderError) -> Self {
        match error.kind {
            ErrorKind::NotFound
            | ErrorKind::NotPermitted
            | ErrorKind::Unsupported
            | ErrorKind::BadResponse => Self::Skip(error.kind.to_string()),
            // Asking again could lock the account.
            ErrorKind::AuthRejected | ErrorKind::AuthLockedOut | ErrorKind::Tls => Self::GiveUp,
            _ => Self::Later,
        }
    }
}

impl From<RoveError> for Stop {
    fn from(error: RoveError) -> Self {
        tracing::warn!(%error, "the downloads stop");
        Self::GiveUp
    }
}

impl From<std::io::Error> for Stop {
    /// The disk is full or gone, which the next file would find as well.
    fn from(error: std::io::Error) -> Self {
        tracing::error!(%error, "a download could not be written");
        Self::GiveUp
    }
}

impl Rove {
    /// Keeps the files of a track, an album or a playlist. It is done once the wish is stored. The files come in the
    /// background, if need be after the next start. Tracks that are added to a playlist later are not fetched by
    /// themselves, and those in a local folder are there already.
    pub fn download(
        self: &Arc<Self>,
        kept: Kept,
    ) -> impl Future<Output = Result<(), RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_blocking(move |this| {
            for source in this.write_library(move |tx| downloads::want(tx, kept, LOCAL))? {
                rove.fetch_downloads(source);
            }
            Ok(())
        })
    }

    /// Deletes the files again, also those that other albums or playlists with the same tracks show as kept.
    pub fn remove_download(
        self: &Arc<Self>,
        kept: Kept,
    ) -> impl Future<Output = Result<(), RoveError>> + Send + 'static {
        self.run_blocking(move |rove| {
            for (source, id) in rove.write_library(move |tx| downloads::unwant(tx, kept))? {
                rove.downloads.delete(&source, id);
            }
            Ok(())
        })
    }

    pub fn download_progress(&self, kept: Kept) -> Result<Progress, RoveError> {
        Ok(self
            .db
            .read(|conn| downloads::progress(conn, kept, LOCAL))?)
    }

    /// The file of a track that was downloaded.
    pub(crate) fn downloaded(&self, track: &ItemKey) -> Option<PathBuf> {
        let id = self
            .db
            .read(|conn| downloads::file_of(conn, track))
            .ok()??;
        // The user may have deleted it by hand. The server still has it.
        Some(self.downloads.file(&track.source, id)).filter(|file| file.is_file())
    }

    /// Fetches what is waiting, and goes on trying while the server is away. Does not block.
    pub(crate) fn fetch_downloads(self: &Arc<Self>, source: SourceId) {
        // Whoever is at it already looks again before the end.
        let Some(mut busy) = Busy::start(self, &source) else {
            return;
        };
        let rove = Arc::clone(self);
        // It starts by itself. Closing ends it, and the next start goes on.
        drop(
            self.run_operation(self.new_operation(), move |_| async move {
                let known = source.clone();
                rove.in_background(move |rove| {
                    let tidied = known.clone();
                    let ids = rove.db.write(move |tx| downloads::tidy(tx, &tidied))?;
                    rove.downloads.sweep(&known, &ids);
                    Ok(())
                })
                .await?;
                let mut pause = FIRST_PAUSE;
                loop {
                    while let Some(next) = rove.next_download(&source).await? {
                        let id = next.id;
                        match rove.fetch(next).await {
                            Ok(()) => pause = FIRST_PAUSE,
                            Err(Stop::Later) => {
                                tokio::time::sleep(pause).await;
                                pause = (pause * 2).min(LONGEST_PAUSE);
                            }
                            Err(Stop::GiveUp) => return Ok(()),
                            Err(Stop::Skip(reason)) => {
                                tracing::warn!(%source, reason, "a track cannot be downloaded");
                                let source = source.clone();
                                rove.in_background(move |rove| {
                                    rove.write_library(move |tx| downloads::fail(tx, id, &reason))?;
                                    rove.downloads.delete(&source, id);
                                    Ok(())
                                })
                                .await?;
                            }
                        }
                    }
                    drop(busy);
                    // What came after the last look found someone at it.
                    if rove.next_download(&source).await?.is_none() {
                        return Ok(());
                    }
                    match Busy::start(&rove, &source) {
                        Some(again) => busy = again,
                        None => return Ok(()),
                    }
                }
            }),
        );
    }

    async fn next_download(
        self: &Arc<Self>,
        source: &SourceId,
    ) -> Result<Option<Waiting>, RoveError> {
        let source = source.clone();
        self.in_background(move |rove| Ok(rove.db.read(|conn| downloads::next(conn, &source))?))
            .await
    }

    async fn fetch(self: &Arc<Self>, wanted: Waiting) -> Result<(), Stop> {
        let Waiting {
            id,
            track,
            bytes_total,
        } = wanted;
        let provider = self.provider_of(&track.source).await?;
        let path = self.downloads.file(&track.source, id);
        let unfinished = path.with_extension(UNFINISHED);
        let (mut file, there) = in_thread({
            let unfinished = unfinished.clone();
            move || open(&unfinished, bytes_total.is_some())
        })
        .await?;
        let mut stream = match open_stream(&provider, &track, there).await {
            // Nothing is left to fetch, or the server cannot go on in the middle.
            Err(error) if there > 0 && matches!(Stop::from(error.clone()), Stop::Skip(_)) => {
                open_stream(&provider, &track, 0).await?
            }
            other => other?,
        };
        let StreamStart::Byte(mut start) = stream.info().start else {
            return Err(Stop::Skip("the server changed the file".to_owned()));
        };
        let total = stream.info().total_bytes;
        if start > there || (start > 0 && total != bytes_total) {
            // It is another file by now.
            stream = open_stream(&provider, &track, 0).await?;
            start = 0;
        }
        if start == 0 {
            self.in_background(move |rove| {
                Ok(rove
                    .db
                    .write(move |tx| downloads::set_total(tx, id, total))?)
            })
            .await?;
        }
        file = in_thread(move || {
            file.set_len(start)?;
            file.seek(SeekFrom::Start(start))?;
            Ok(file)
        })
        .await?;
        let mut length = start;
        loop {
            let (piece, end) = read_piece(&mut *stream).await;
            length += piece.len() as u64;
            file = in_thread(move || file.write_all(&piece).map(|()| file)).await?;
            let (known, end) = (track.clone(), end?);
            let wanted = self
                .in_background(move |rove| {
                    Ok(rove
                        .db
                        .read(|conn| downloads::is_wanted(conn, id, &known))?)
                })
                .await?;
            if !wanted {
                // Whoever gave it up deleted the file, or could not while it was open.
                drop(file);
                in_thread(move || {
                    remove(&unfinished, |file| fs::remove_file(file));
                    Ok(())
                })
                .await?;
                return Ok(());
            }
            if end {
                break;
            }
        }
        if total.is_some_and(|total| total != length) || length == 0 {
            // The connection ended early without an error.
            return Err(Stop::Later);
        }
        let kept = self
            .in_background(move |rove| {
                let moved = file.sync_all().and_then(|()| {
                    drop(file);
                    fs::rename(&unfinished, &path)
                });
                match moved {
                    // Given up just now.
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        return Ok(Ok(()));
                    }
                    Err(error) => return Ok(Err(error)),
                    Ok(()) => {}
                }
                if !rove.write_library(move |tx| downloads::finish(tx, id, &track, length))? {
                    remove(&path, |file| fs::remove_file(file));
                }
                Ok(Ok(()))
            })
            .await?;
        Ok(kept?)
    }
}

/// The file to go on with, and how much of it is there.
fn open(unfinished: &Path, go_on: bool) -> std::io::Result<(File, u64)> {
    if let Some(folder) = unfinished.parent() {
        fs::create_dir_all(folder)?;
    }
    let file = File::options()
        .create(true)
        .write(true)
        .truncate(!go_on)
        .open(unfinished)?;
    let there = file.metadata()?.len();
    Ok((file, there))
}

async fn open_stream(
    provider: &Arc<dyn Provider>,
    track: &ItemKey,
    start: u64,
) -> Result<Box<dyn ByteStream>, ProviderError> {
    let Playback::Stream(source) = provider.playback() else {
        return Err(ErrorKind::Unsupported.into());
    };
    let request = StreamRequest {
        start: StreamStart::Byte(start),
        quality: Quality::Original,
    };
    source.open(track, request).await
}

/// What arrived, also before an error, and whether that was the end.
async fn read_piece(stream: &mut dyn ByteStream) -> (Vec<u8>, Result<bool, ProviderError>) {
    let mut piece = vec![0; PIECE];
    let mut length = 0;
    let end = loop {
        if length == piece.len() {
            break Ok(false);
        }
        match stream.read(&mut piece[length..]).await {
            Ok(0) => break Ok(true),
            Ok(count) => length += count,
            Err(error) => break Err(error),
        }
    };
    piece.truncate(length);
    (piece, end)
}

async fn in_thread<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> std::io::Result<T> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|error| Err(std::io::Error::other(error)))
}

/// Takes the source out of the set again, however the work ends.
struct Busy(Arc<Rove>, SourceId);

impl Busy {
    fn start(rove: &Arc<Rove>, id: &SourceId) -> Option<Self> {
        let first = lock(&rove.downloads.busy).insert(id.clone());
        first.then(|| Self(Arc::clone(rove), id.clone()))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        lock(&self.0.downloads.busy).remove(&self.1);
    }
}
