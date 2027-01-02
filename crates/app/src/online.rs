//! Filling in what the library does not say, from public services, in the background.
//!
//! Playing and the library never wait for this. Nothing is asked unless the user turned it on.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rove_db::DbError;
use rove_db::repo::browse;
use rove_db::repo::facts::{self, Coverless, Lookup, Note, OpenAlbum, Origin};
use rove_metadata::{Cover, CoverSize, Endpoints, Outcome, Services, Song, Wanted};
use rove_net::NetError;
use rove_types::config::OnlineConfig;
use rove_types::{ArtworkRef, ErrorKind, ItemKey, Lyrics, RoveError, SourceId};
use tokio::sync::Notify;

use crate::artwork::keep;
use crate::session::Rove;
use crate::{internal, lock};

/// After this many albums the client is told, so that lists do not move with every one.
const BATCH: u32 = 20;
const FIRST_PAUSE: Duration = Duration::from_secs(30);
/// Pauses double. After the last one, the next start or reading of a source tries again.
const PAUSES: u32 = 6;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// People add to the services all the time, so what was not there is asked for again.
const AGAIN_MS: i64 = 60 * DAY_MS;
const AFTER_FAILURE_MS: i64 = 7 * DAY_MS;

pub(crate) struct Online {
    services: Mutex<Option<Arc<Services>>>,
    endpoints: Mutex<Endpoints>,
    run: Mutex<Run>,
    /// Ends a pause early.
    wake: Notify,
}

#[derive(Default)]
struct Run {
    on: bool,
    /// Something changed since the run last looked.
    again: bool,
}

impl Online {
    pub(crate) fn new() -> Self {
        Self {
            services: Mutex::default(),
            endpoints: Mutex::default(),
            run: Mutex::default(),
            wake: Notify::new(),
        }
    }

    /// Made when first needed, as most starts of the program need none.
    fn services(&self) -> Result<Arc<Services>, RoveError> {
        let mut services = lock(&self.services);
        if let Some(services) = &*services {
            return Ok(Arc::clone(services));
        }
        let new = Services::new(&lock(&self.endpoints))
            .map_err(|_| internal("the clients of the online services"))?;
        Ok(Arc::clone(services.insert(Arc::new(new))))
    }
}

/// How far a service got with what there was to ask.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// There may be more.
    More,
    Done,
    /// It cannot be reached, or asked for a pause.
    Away,
}

/// What is known about an album beyond its row, for its page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlbumDetails {
    /// Of its tags or its server, or else of MusicBrainz. The most common first.
    pub genres: Vec<String>,
    pub label: Option<String>,
}

impl Rove {
    /// Whether and which services are asked. Turning one on starts looking for what is missing. Turning it off ends
    /// that; what was found stays until [`forget_online_info`](Self::forget_online_info).
    pub fn set_online(&self, online: OnlineConfig) -> Result<(), RoveError> {
        self.update_config(|config| config.online = online)
    }

    /// Removes all that came from the services. What is turned on then begins anew.
    pub fn forget_online_info(&self) -> Result<(), RoveError> {
        self.write_library(|tx| {
            for origin in Origin::ALL {
                facts::forget(tx, origin)?;
            }
            Ok(())
        })?;
        if let Ok(source) = SourceId::new(facts::COVER_SOURCE) {
            self.covers.forget(&source);
        }
        self.look_up_online();
        Ok(())
    }

    /// Uses services at other addresses. For tests.
    #[doc(hidden)]
    pub fn set_online_endpoints(&self, endpoints: Endpoints) {
        *lock(&self.online.endpoints) = endpoints;
        *lock(&self.online.services) = None;
    }

    pub fn album_details(&self, album: i64) -> Result<AlbumDetails, RoveError> {
        Ok(self.db.read(|conn| facts::album_details(conn, album))?)
            .map(|(genres, label)| AlbumDetails { genres, label })
    }

    /// Looks for what is missing, if the user wants that. It is called whenever something can be missing, and does not
    /// block.
    pub(crate) fn look_up_online(&self) {
        if !self.config().online.enabled {
            return;
        }
        let Some(rove) = self.me.upgrade() else {
            return;
        };
        {
            let mut run = lock(&self.online.run);
            if run.on {
                run.again = true;
                self.online.wake.notify_one();
                return;
            }
            *run = Run {
                on: true,
                again: false,
            };
        }
        let running = Running(rove);
        // It starts by itself. Closing ends it, and the next start goes on.
        drop(
            self.run_operation(self.new_operation(), move |_| async move {
                let rove = &running.0;
                loop {
                    let result = rove.look_up_all().await;
                    if let Err(error) = &result {
                        tracing::warn!(%error, "looking up online stopped");
                    }
                    let mut run = lock(&rove.online.run);
                    if result.is_err() || !run.again {
                        // In the same breath, so that no call in between is lost.
                        run.on = false;
                        return result;
                    }
                    run.again = false;
                }
            }),
        );
    }

    async fn look_up_all(self: &Arc<Self>) -> Result<(), RoveError> {
        let mut pause = FIRST_PAUSE;
        for _ in 0..PAUSES {
            let (mut albums, mut covers) = (Step::More, Step::More);
            loop {
                if albums == Step::More {
                    albums = self.look_up_albums().await?;
                }
                // Also while albums go on, because each batch of them gives new ids to ask with.
                if covers != Step::Away {
                    covers = self.look_up_covers().await?;
                }
                if albums != Step::More && covers != Step::More {
                    break;
                }
            }
            if albums != Step::Away && covers != Step::Away {
                return Ok(());
            }
            tokio::select! {
                () = tokio::time::sleep(pause) => pause *= 2,
                () = self.online.wake.notified() => {}
            }
        }
        Ok(())
    }

    fn wants(&self, part: fn(&OnlineConfig) -> bool) -> bool {
        let online = self.config().online;
        online.enabled && part(&online)
    }

    async fn look_up_albums(self: &Arc<Self>) -> Result<Step, RoveError> {
        if !self.wants(|online| online.album_info) {
            return Ok(Step::Done);
        }
        let services = self.online.services()?;
        let open = self
            .in_background(|rove| {
                let now = rove.now_ms();
                Ok(rove
                    .db
                    .read(|conn| facts::albums_to_look_up(conn, now, BATCH))?)
            })
            .await?;
        let mut step = if open.is_empty() {
            Step::Done
        } else {
            Step::More
        };
        let mut found = false;
        for album in open {
            if !self.wants(|online| online.album_info) {
                step = Step::Done;
                break;
            }
            let wanted = Wanted {
                title: album.title.clone(),
                artist: album.artist.clone(),
                tracks: album.tracks,
                year: album.year,
            };
            let outcome = services
                .musicbrainz
                .album(album.mbid.as_deref(), &wanted)
                .await;
            if let Err(error) = &outcome
                && is_away(error)
            {
                tracing::info!(%error, "MusicBrainz cannot be asked now");
                step = Step::Away;
                break;
            }
            found |= matches!(outcome, Ok(Outcome::Found(_)));
            self.in_background(move |rove| rove.keep_album(album, outcome))
                .await?;
        }
        self.announce(found).await?;
        Ok(step)
    }

    fn keep_album(
        &self,
        album: OpenAlbum,
        outcome: Result<Outcome, NetError>,
    ) -> Result<(), RoveError> {
        let now = self.now_ms();
        let (lookup, again) = match &outcome {
            Ok(Outcome::Found(_)) => (Lookup::Found, None),
            Ok(Outcome::Unsure) => (Lookup::Unsure, Some(AGAIN_MS)),
            Ok(Outcome::Nothing) => (Lookup::Nothing, Some(AGAIN_MS)),
            Err(error) => {
                tracing::warn!(%error, "MusicBrainz did not answer about an album");
                (Lookup::Failed, Some(AFTER_FAILURE_MS))
            }
        };
        self.db.write(move |tx| {
            if let Ok(Outcome::Found(info)) = outcome {
                rove_metadata::store_album(tx, album.identity, &info, now)?;
            }
            let (from, key) = (Origin::MusicBrainz, album.lookup_key());
            facts::note_lookup(tx, from, &key, lookup, again.map(|ms| now + ms))
        })?;
        Ok(())
    }

    async fn look_up_covers(self: &Arc<Self>) -> Result<Step, RoveError> {
        if !self.wants(|online| online.covers) {
            return Ok(Step::Done);
        }
        let services = self.online.services()?;
        let open = self
            .in_background(|rove| {
                let now = rove.now_ms();
                Ok(rove
                    .db
                    .read(|conn| facts::albums_without_cover(conn, now, BATCH))?)
            })
            .await?;
        let mut step = if open.is_empty() {
            Step::Done
        } else {
            Step::More
        };
        let mut found = false;
        for album in open {
            if !self.wants(|online| online.covers) {
                step = Step::Done;
                break;
            }
            let outcome = find_cover(&services, &album).await;
            if let Err(error) = &outcome
                && is_away(error)
            {
                tracing::info!(%error, "the Cover Art Archive cannot be asked now");
                step = Step::Away;
                break;
            }
            found |= matches!(outcome, Ok(Some(_)));
            self.in_background(move |rove| rove.keep_cover(&album, outcome))
                .await?;
        }
        self.announce(found).await?;
        Ok(step)
    }

    fn keep_cover(
        &self,
        album: &Coverless,
        outcome: Result<Option<(Cover, Vec<u8>)>, NetError>,
    ) -> Result<(), RoveError> {
        let now = self.now_ms();
        let (lookup, again) = match &outcome {
            Ok(Some(_)) => (Lookup::Found, None),
            Ok(None) => (Lookup::Nothing, Some(AGAIN_MS)),
            Err(error) => {
                tracing::warn!(%error, "the Cover Art Archive did not answer about an album");
                (Lookup::Failed, Some(AFTER_FAILURE_MS))
            }
        };
        let cover = outcome.ok().flatten();
        if let Some((cover, bytes)) = &cover
            && let Ok(source) = SourceId::new(facts::COVER_SOURCE)
        {
            let artwork = ArtworkRef {
                source,
                remote_id: cover.id().into(),
            };
            let file = self.covers.file(&artwork, CoverSize::Small.px());
            // It is fetched again when it is shown.
            let _ = keep(&file, bytes);
        }
        let (identity, key) = (album.identity, album.lookup_key());
        self.db.write(move |tx| {
            let from = Origin::CoverArtArchive;
            if let Some((cover, _)) = cover {
                let note = Note {
                    origin: from,
                    confidence: 1.0,
                    now_ms: now,
                };
                facts::put_text(tx, identity, facts::COVER, &cover.id(), note)?;
            }
            facts::note_lookup(tx, from, &key, lookup, again.map(|ms| now + ms))
        })?;
        Ok(())
    }

    async fn announce(self: &Arc<Self>, found: bool) -> Result<(), RoveError> {
        if !found {
            return Ok(());
        }
        self.in_background(|rove| rove.write_library(|tx| facts::announce(tx)))
            .await
    }

    /// A cover that was found before, in the size that is needed now.
    pub(crate) async fn fetch_online_cover(
        &self,
        artwork: &ArtworkRef,
        px: u32,
    ) -> Result<Vec<u8>, RoveError> {
        let missing = RoveError::NotFound { what: "cover" };
        let cover = Cover::parse(&artwork.remote_id);
        let Some(cover) = cover.filter(|_| self.wants(|online| online.covers)) else {
            return Err(missing);
        };
        let size = CoverSize::for_px(px);
        let found = self.online.services()?.cover_art.front(&cover, size).await;
        found
            .map_err(|error| source_error(Origin::CoverArtArchive, error))?
            .ok_or(missing)
    }

    /// Lyrics from LRCLIB, kept from before or asked for now.
    pub(crate) async fn online_lyrics(
        self: &Arc<Self>,
        track: &ItemKey,
    ) -> Result<Option<Lyrics>, RoveError> {
        let key = track.clone();
        let known = self
            .in_background(move |rove| {
                let now = rove.now_ms();
                Ok(rove.db.read(|conn| known_lyrics(conn, &key, now))?)
            })
            .await?;
        let (identity, song) = match known {
            Known::Lyrics(lyrics) => return Ok(Some(lyrics)),
            Known::Ask(identity, song) if self.wants(|online| online.lyrics) => (identity, song),
            Known::Ask(..) | Known::Nothing => return Ok(None),
        };
        let found = self.online.services()?.lrclib.lyrics(&song).await;
        let text = found.map_err(|error| source_error(Origin::Lrclib, error))?;
        self.in_background(move |rove| {
            let now = rove.now_ms();
            Ok(rove.db.write(move |tx| {
                let (lookup, again) = match &text {
                    Some(_) => (Lookup::Found, None),
                    None => (Lookup::Nothing, Some(now + AGAIN_MS)),
                };
                if let Some(text) = &text {
                    rove_metadata::keep_lyrics(tx, identity, text, now)?;
                }
                facts::note_lookup(tx, Origin::Lrclib, &lyrics_key(identity), lookup, again)?;
                rove_metadata::kept_lyrics(tx, identity)
            })?)
        })
        .await
    }
}

enum Known {
    Lyrics(Lyrics),
    Ask(i64, Song),
    /// Nobody has any, as far as we know.
    Nothing,
}

fn lyrics_key(identity: i64) -> String {
    format!("track:{identity}")
}

fn known_lyrics(
    conn: &rove_db::rusqlite::Connection,
    key: &ItemKey,
    now_ms: i64,
) -> Result<Known, DbError> {
    let Some(track) = browse::track_by_key(conn, key)? else {
        return Ok(Known::Nothing);
    };
    if let Some(lyrics) = rove_metadata::kept_lyrics(conn, track.identity)? {
        return Ok(Known::Lyrics(lyrics));
    }
    let lookup = lyrics_key(track.identity);
    if !facts::is_due(conn, Origin::Lrclib, &lookup, now_ms)? {
        return Ok(Known::Nothing);
    }
    let song = Song {
        title: track.title,
        artist: track.artist_text,
        album: track.album_title,
        duration_ms: track.duration_ms,
    };
    Ok(Known::Ask(track.identity, song))
}

/// The edition in the library is better than any edition of the album.
async fn find_cover(
    services: &Services,
    album: &Coverless,
) -> Result<Option<(Cover, Vec<u8>)>, NetError> {
    let release = album.release.clone().map(Cover::Release);
    let group = album.release_group.clone().map(Cover::ReleaseGroup);
    for cover in release.into_iter().chain(group) {
        let image = services.cover_art.front(&cover, CoverSize::Small).await?;
        if let Some(image) = image {
            return Ok(Some((cover, image)));
        }
    }
    Ok(None)
}

/// Whether it is the service or the network, and not this one question.
fn is_away(error: &NetError) -> bool {
    !matches!(error.kind, ErrorKind::BadResponse | ErrorKind::NotFound)
}

fn source_error(origin: Origin, error: NetError) -> RoveError {
    match SourceId::new(origin.as_str()) {
        Ok(source_id) => RoveError::Source {
            source_id,
            kind: error.kind,
            retry_after: error.retry_after,
            detail: error.detail,
        },
        Err(_) => internal("the name of a service"),
    }
}

/// Lets another run begin, also when this one is cut off.
struct Running(Arc<Rove>);

impl Drop for Running {
    fn drop(&mut self) {
        lock(&self.0.online.run).on = false;
    }
}
