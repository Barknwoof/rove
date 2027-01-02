//! Search, stars, ratings and play reports.

use rove_provider::{
    ErrorKind, Favourites, Fut, PlayReport, PlayReports, PlayState, PlayingNow, ProviderError,
    Ratings, Search, SearchHits, SearchLimits,
};
use rove_types::{ItemKey, ItemKind, Rating};

use crate::SubsonicProvider;
use crate::map;

/// The most that servers give for one kind.
const MAX_HITS: u32 = 500;

impl SubsonicProvider {
    async fn find(&self, text: &str, limits: SearchLimits) -> Result<SearchHits, ProviderError> {
        // Servers answer an empty search, also one of two quotation marks, with the whole library.
        if text.chars().all(|c| c == '"' || c.is_whitespace()) {
            return Ok(SearchHits::default());
        }
        let [songs, albums, artists] = [limits.tracks, limits.albums, limits.artists]
            .map(|limit| limit.min(MAX_HITS).to_string());
        let parameters = [
            ("query", text.trim()),
            ("songCount", &songs),
            ("albumCount", &albums),
            ("artistCount", &artists),
        ];
        let reply = self.client.call("search3", &parameters).await?;
        let found = reply.search_result3.unwrap_or_default();
        let source = self.source();
        // Some servers ignore a limit of zero.
        let most = |limit: u32| limit as usize;
        Ok(SearchHits {
            tracks: (found.song.into_iter())
                .filter_map(|song| map::track(source, song))
                .take(most(limits.tracks))
                .collect(),
            albums: (found.album.into_iter())
                .filter_map(|album| map::album(source, album))
                .take(most(limits.albums))
                .collect(),
            artists: (found.artist.into_iter())
                .filter_map(|artist| map::artist(source, artist))
                .take(most(limits.artists))
                .collect(),
        })
    }

    async fn star(&self, item: &ItemKey, favourite: bool) -> Result<(), ProviderError> {
        self.check_key(item)?;
        let name = match item.kind {
            ItemKind::Track => "id",
            ItemKind::Album => "albumId",
            ItemKind::Artist => "artistId",
            ItemKind::Playlist | ItemKind::Genre => return Err(ErrorKind::Unsupported.into()),
        };
        let endpoint = if favourite { "star" } else { "unstar" };
        let parameters = [(name, &*item.remote_id)];
        self.client.call(endpoint, &parameters).await.map(drop)
    }

    async fn rate(&self, item: &ItemKey, rating: Option<Rating>) -> Result<(), ProviderError> {
        self.check_key(item)?;
        let known = match item.kind {
            ItemKind::Track => true,
            // The original API only rates folders, and an album's id can be that of some other folder.
            ItemKind::Album | ItemKind::Artist => self.client.server().await?.open_subsonic,
            ItemKind::Playlist | ItemKind::Genre => false,
        };
        if !known {
            return Err(ErrorKind::Unsupported.into());
        }
        let rating = rating.map_or(0, Rating::stars).to_string();
        let parameters = [("id", &*item.remote_id), ("rating", &*rating)];
        self.client.call("setRating", &parameters).await.map(drop)
    }

    async fn report_now(&self, status: PlayingNow) -> Result<(), ProviderError> {
        self.check_key(&status.track)?;
        let id = &*status.track.remote_id;
        let server = self.client.server().await?;
        if server.capabilities.supports("playbackReport", 1) {
            let state = match status.state {
                PlayState::Starting => "starting",
                PlayState::Playing => "playing",
                PlayState::Paused => "paused",
                PlayState::Stopped => "stopped",
            };
            let parameters = [
                ("mediaId", id),
                ("mediaType", "song"),
                ("positionMs", &*status.position_ms.to_string()),
                ("state", state),
                // Rove decides what counts as a play and says so with `submit`.
                ("ignoreScrobble", "true"),
            ];
            return self
                .client
                .add("reportPlayback", &parameters)
                .await
                .map(drop);
        }
        match status.state {
            PlayState::Starting | PlayState::Playing => {
                let parameters = [("id", id), ("submission", "false")];
                self.client.add("scrobble", &parameters).await.map(drop)
            }
            PlayState::Paused | PlayState::Stopped => Ok(()),
        }
    }

    async fn report_plays(&self, plays: &[PlayReport]) -> Result<(), ProviderError> {
        for play in plays {
            self.check_key(&play.track)?;
        }
        if plays.is_empty() {
            return Ok(());
        }
        let times: Vec<_> = plays
            .iter()
            .map(|play| play.started_ms.to_string())
            .collect();
        let mut parameters = vec![("submission", "true")];
        for (play, time) in plays.iter().zip(&times) {
            parameters.push(("id", &*play.track.remote_id));
            parameters.push(("time", time));
        }
        self.client.add("scrobble", &parameters).await.map(drop)
    }
}

impl Search for SubsonicProvider {
    fn search<'a>(&'a self, text: &'a str, limits: SearchLimits) -> Fut<'a, SearchHits> {
        Box::pin(self.find(text, limits))
    }
}

impl Favourites for SubsonicProvider {
    fn set_favourite<'a>(&'a self, item: &'a ItemKey, favourite: bool) -> Fut<'a, ()> {
        Box::pin(self.star(item, favourite))
    }
}

impl Ratings for SubsonicProvider {
    fn set_rating<'a>(&'a self, item: &'a ItemKey, rating: Option<Rating>) -> Fut<'a, ()> {
        Box::pin(self.rate(item, rating))
    }
}

impl PlayReports for SubsonicProvider {
    fn playing_now(&self, status: PlayingNow) -> Fut<'_, ()> {
        Box::pin(self.report_now(status))
    }

    fn submit<'a>(&'a self, plays: &'a [PlayReport]) -> Fut<'a, ()> {
        Box::pin(self.report_plays(plays))
    }
}
