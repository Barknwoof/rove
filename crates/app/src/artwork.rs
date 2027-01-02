//! Covers, fetched from their source and kept in the cache folder.

use std::fs;
use std::future::Future;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use rove_db::repo::facts;
use rove_metadata::CoverSize;
use rove_types::{ArtworkRef, ErrorKind, RoveError, SourceId};
use tokio::sync::Semaphore;

use crate::session::Rove;

const FOLDER: &str = "artwork";
/// A source has four connections, and the music and the sync need some of them.
const TOGETHER: usize = 2;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_CACHE_BYTES: u64 = 256 * 1024 * 1024;
/// Not every server gives a changed cover another name.
const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

pub(crate) struct Covers {
    folder: PathBuf,
    fetching: Semaphore,
    tidied: AtomicBool,
}

impl Covers {
    pub(crate) fn new(cache: &Path) -> Self {
        Self {
            folder: cache.join(FOLDER),
            fetching: Semaphore::new(TOGETHER),
            tidied: AtomicBool::new(false),
        }
    }

    pub(crate) fn file(&self, artwork: &ArtworkRef, max_px: u32) -> PathBuf {
        // Ids can hold anything, so they do not become file names. Another hash in another version of Rove only means
        // that the cover is fetched again.
        let mut hasher = DefaultHasher::new();
        (&*artwork.remote_id, max_px).hash(&mut hasher);
        let name = format!("{:016x}", hasher.finish());
        self.folder.join(artwork.source.as_str()).join(name)
    }

    /// Problems here only cost speed, so they are not reported.
    pub(crate) fn forget(&self, source: &SourceId) {
        let _ = fs::remove_dir_all(self.folder.join(source.as_str()));
    }

    /// Removes what is old, and then the oldest until the rest is small enough.
    fn tidy(&self, max_bytes: u64, now: SystemTime) {
        let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        for folder in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            for file in fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                if let Ok(data) = file.metadata()
                    && let Ok(time) = data.modified()
                {
                    files.push((time, data.len(), file.path()));
                }
            }
        }
        // The newest first.
        files.sort_unstable_by(|a, b| b.cmp(a));
        let mut total: u64 = 0;
        for (time, size, path) in files {
            total = total.saturating_add(size);
            let old = now.duration_since(time).is_ok_and(|age| age > MAX_AGE);
            if old || total > max_bytes {
                let _ = fs::remove_file(path);
            }
        }
    }
}

pub(crate) fn keep(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    // Two can fetch the same cover at once. Each replaces the file as a whole.
    let unfinished = file.with_extension(format!("{:?}", std::thread::current().id()));
    fs::write(&unfinished, bytes)?;
    fs::rename(&unfinished, file)
}

impl Rove {
    /// The encoded image, about `max_px` wide. From the cache if it is there, so also while the source is away.
    pub fn artwork(
        self: &Arc<Self>,
        artwork: ArtworkRef,
        max_px: u32,
    ) -> impl Future<Output = Result<Vec<u8>, RoveError>> + Send + 'static {
        let rove = Arc::clone(self);
        self.run_operation(self.new_operation(), move |_| async move {
            let online = artwork.source.as_str() == facts::COVER_SOURCE;
            // The archive has only some sizes.
            let max_px = if online {
                CoverSize::for_px(max_px).px()
            } else {
                max_px
            };
            let file = rove.covers.file(&artwork, max_px);
            let kept = file.clone();
            let kept = rove
                .in_background(move |rove| {
                    if !rove.covers.tidied.swap(true, Ordering::Relaxed) {
                        rove.covers.tidy(MAX_CACHE_BYTES, SystemTime::now());
                    }
                    Ok(fs::read(kept).ok())
                })
                .await?;
            if let Some(bytes) = kept {
                return Ok(bytes);
            }
            let bytes = if online {
                rove.fetch_online_cover(&artwork, max_px).await?
            } else {
                rove.fetch_artwork(&artwork, max_px).await?
            };
            rove.in_background(move |_| {
                if let Err(error) = keep(&file, &bytes) {
                    tracing::warn!(%error, "a cover was not kept");
                }
                Ok(bytes)
            })
            .await
        })
    }

    async fn fetch_artwork(
        self: &Arc<Self>,
        artwork: &ArtworkRef,
        max_px: u32,
    ) -> Result<Vec<u8>, RoveError> {
        // Never closed.
        let _turn = self.covers.fetching.acquire().await;
        let id = &artwork.source;
        let provider = self.provider_of(id).await?;
        let body = provider.catalogue().artwork(artwork, Some(max_px)).await;
        let mut body = body.map_err(|error| error.for_source(id.clone()))?;
        let (mut bytes, mut buffer) = (Vec::new(), vec![0; 64 * 1024]);
        loop {
            let count = body.read(&mut buffer).await;
            match count.map_err(|error| error.for_source(id.clone()))? {
                0 => return Ok(bytes),
                count => bytes.extend_from_slice(&buffer[..count]),
            }
            if bytes.len() > MAX_BYTES {
                let error = rove_provider::ProviderError::new(ErrorKind::BadResponse, "too large");
                return Err(error.for_source(id.clone()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_covers_go_first() {
        let folder = tempfile::tempdir().unwrap();
        let covers = Covers::new(folder.path());
        let now = SystemTime::now();
        let file = |name: &str, days: u64| {
            let artwork = ArtworkRef {
                source: SourceId::new("home").unwrap(),
                remote_id: name.into(),
            };
            let path = covers.file(&artwork, 1);
            keep(&path, &[0; 100]).unwrap();
            let time = now - Duration::from_secs(days * 24 * 60 * 60);
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(time).unwrap();
            path
        };
        let files = [file("a/../b", 1), file("b", 2), file("c", 3), file("d", 31)];
        covers.tidy(1000, now);
        assert_eq!(
            files.each_ref().map(|file| file.exists()),
            [true, true, true, false]
        );
        covers.tidy(250, now);
        assert_eq!(
            files.each_ref().map(|file| file.exists()),
            [true, true, false, false]
        );
        covers.forget(&SourceId::new("home").unwrap());
        assert!(!files[0].exists());
    }
}
