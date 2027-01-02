//! The optional parts, apart from playlists.

use rove_provider::{
    ErrorKind, Favourites, LyricsSource, PlayReport, PlayReports, PlayState, PlayingNow,
    QueueSnapshot, Ratings, RemoteQueue, Search, SearchHits, SearchLimits, Similarity,
};
use rove_types::{Item, ItemKey, ItemKind, Rating};

use super::{Found, Suite};

const NOT_FOUND: ErrorKind = ErrorKind::NotFound;

fn name(item: &Item) -> &str {
    match item {
        Item::Track(track) => &track.title,
        Item::Album(album) => &album.title,
        Item::Artist(artist) => &artist.name,
    }
}

fn starred(item: &Item) -> bool {
    match item {
        Item::Track(track) => track.starred_ms,
        Item::Album(album) => album.starred_ms,
        Item::Artist(artist) => artist.starred_ms,
    }
    .is_some()
}

fn rating(item: &Item) -> Option<Rating> {
    match item {
        Item::Track(track) => track.rating,
        Item::Album(album) => album.rating,
        Item::Artist(artist) => artist.rating,
    }
}

impl Suite<'_> {
    pub(super) async fn features(&mut self, found: &Found) {
        let features = self.provider.features();
        let Some(track) = found.first(ItemKind::Track) else {
            return self.skip("features", "the library has no track");
        };
        if let Some(search) = features.search {
            self.search(search, found).await;
        }
        if let Some(favourites) = features.favourites {
            self.favourites(favourites, track).await;
        }
        if let Some(ratings) = features.ratings {
            self.ratings(ratings, track).await;
        }
        if let Some(playlists) = features.playlists {
            self.playlists(playlists, found).await;
        }
        if let Some(lyrics) = features.lyrics {
            self.lyrics(lyrics, found).await;
        }
        if let Some(reports) = features.play_reports {
            self.play_reports(reports, track).await;
        }
        if let Some(queue) = features.remote_queue {
            self.remote_queue(queue, found).await;
        }
        if let Some(similarity) = features.similarity {
            self.similarity(similarity, found).await;
        }
    }

    async fn search(&mut self, search: &dyn Search, found: &Found) {
        const PART: &str = "search";
        for kind in [ItemKind::Track, ItemKind::Album, ItemKind::Artist] {
            let Some(item) = found.items.iter().find(|item| item.key().kind == kind) else {
                continue;
            };
            let only = |wanted| if kind == wanted { 1 } else { 0 };
            let limits = SearchLimits {
                tracks: only(ItemKind::Track),
                albums: only(ItemKind::Album),
                artists: only(ItemKind::Artist),
            };
            let answer = search.search(name(item), limits).await;
            let Some(mut hits) = self.succeeded(PART, "search", answer) else {
                continue;
            };
            // How words are joined is up to the server. Navidrome 0.66 finds "Ünï 曲" by each of its words, but not by
            // both, because it looks for other scripts in another way.
            let word = name(item).split_whitespace().next();
            if let Some(word) = word.filter(|_| hits == SearchHits::default()) {
                let answer = search.search(word, limits).await;
                let Some(again) = self.succeeded(PART, "search", answer) else {
                    continue;
                };
                hits = again;
            }
            let counts = [hits.tracks.len(), hits.albums.len(), hits.artists.len()];
            // Another item may have the same name, so only the number is certain.
            let wanted = [limits.tracks, limits.albums, limits.artists].map(|limit| limit as usize);
            if counts != wanted {
                let what = format!(
                    "asked for {wanted:?} results of a {kind} name and its first word, got {counts:?}"
                );
                self.broken(PART, what);
            }
            for track in &hits.tracks {
                self.check_key(PART, &track.key, ItemKind::Track);
            }
            for album in &hits.albums {
                self.check_key(PART, &album.key, ItemKind::Album);
            }
            for artist in &hits.artists {
                self.check_key(PART, &artist.key, ItemKind::Artist);
            }
        }
        // What a user can type must never break the protocol of the provider.
        let limits = SearchLimits {
            tracks: 1,
            albums: 1,
            artists: 1,
        };
        let odd = "\"&?#%/\\<>' *:曲\u{0301}";
        let answer = search.search(odd, limits).await;
        self.succeeded(PART, "a search with special characters", answer);
    }

    async fn item_now(&mut self, part: &'static str, key: &ItemKey) -> Option<Item> {
        let answer = self.provider.catalogue().item(key).await;
        self.succeeded(part, "reading the item back", answer)
    }

    async fn favourites(&mut self, favourites: &dyn Favourites, track: &ItemKey) {
        const PART: &str = "favourites";
        let foreign = self.foreign(track);
        let answer = favourites.set_favourite(&foreign, true).await;
        self.failed(PART, "an item of another source", NOT_FOUND, answer);
        if !self.options.writes {
            return self.skip(PART, "changes need `writes`");
        }
        let Some(before) = self.item_now(PART, track).await.as_ref().map(starred) else {
            return;
        };
        // Twice each, because repeating must be harmless. The last pair restores the state.
        for wanted in [!before, !before, before, before] {
            let answer = favourites.set_favourite(track, wanted).await;
            self.succeeded(PART, "set_favourite", answer);
            if let Some(item) = self.item_now(PART, track).await {
                self.require(starred(&item) == wanted, PART, "a change did not arrive");
            }
        }
    }

    async fn ratings(&mut self, ratings: &dyn Ratings, track: &ItemKey) {
        const PART: &str = "ratings";
        let foreign = self.foreign(track);
        let answer = ratings.set_rating(&foreign, Rating::new(3)).await;
        self.failed(PART, "an item of another source", NOT_FOUND, answer);
        if !self.options.writes {
            return self.skip(PART, "changes need `writes`");
        }
        let Some(before) = self.item_now(PART, track).await.as_ref().map(rating) else {
            return;
        };
        for wanted in [Rating::new(1), Rating::new(5), None, None, before] {
            let answer = ratings.set_rating(track, wanted).await;
            self.succeeded(PART, "set_rating", answer);
            if let Some(item) = self.item_now(PART, track).await {
                self.require(rating(&item) == wanted, PART, "a change did not arrive");
            }
        }
    }

    async fn lyrics(&mut self, lyrics: &dyn LyricsSource, found: &Found) {
        const PART: &str = "lyrics";
        let mut seen = false;
        for track in found.keys(ItemKind::Track).take(20) {
            let answer = lyrics.lyrics(track).await;
            for version in self.succeeded(PART, "lyrics", answer).unwrap_or_default() {
                seen = true;
                let timed = version.lines.iter().all(|line| line.start_ms.is_some());
                self.require(
                    !version.synced || timed,
                    PART,
                    "synced lyrics have a line without a time",
                );
            }
        }
        if !seen {
            self.skip(PART, "the first tracks have none");
        }
        let foreign = self.foreign(&self.missing(ItemKind::Track));
        let answer = lyrics.lyrics(&foreign).await;
        self.failed(PART, "a track of another source", NOT_FOUND, answer);
    }

    async fn play_reports(&mut self, reports: &dyn PlayReports, track: &ItemKey) {
        const PART: &str = "play reports";
        let status = |track: ItemKey, state| PlayingNow {
            track,
            state,
            position_ms: 1_000,
        };
        let foreign = self.foreign(track);
        let answer = reports
            .playing_now(status(foreign.clone(), PlayState::Playing))
            .await;
        self.failed(PART, "a status of another source", NOT_FOUND, answer);
        let play = |track| PlayReport {
            track,
            started_ms: 1_700_000_000_000,
        };
        let answer = reports.submit(&[play(foreign)]).await;
        self.failed(PART, "a play of another source", NOT_FOUND, answer);
        if !self.options.writes {
            return self.skip(PART, "reporting needs `writes`");
        }
        for state in [
            PlayState::Starting,
            PlayState::Playing,
            PlayState::Paused,
            PlayState::Stopped,
        ] {
            let answer = reports.playing_now(status(track.clone(), state)).await;
            self.succeeded(PART, "playing_now", answer);
        }
        let answer = reports.submit(&[play(track.clone())]).await;
        self.succeeded(PART, "submit", answer);
        let answer = reports.submit(&[]).await;
        self.succeeded(PART, "submit without plays", answer);
    }

    async fn remote_queue(&mut self, remote: &dyn RemoteQueue, found: &Found) {
        const PART: &str = "remote queue";
        let before = remote.load().await;
        let Some(before) = self.succeeded(PART, "load", before) else {
            return;
        };
        if !self.options.writes {
            return self.skip(PART, "saving needs `writes`");
        }
        let tracks: Vec<_> = found.keys(ItemKind::Track).take(2).cloned().collect();
        let [a, b] = tracks.as_slice() else {
            return self.skip(PART, "saving needs two tracks");
        };
        // The second of two equal tracks, which only an index can name.
        let queue = QueueSnapshot {
            tracks: vec![a.clone(), b.clone(), a.clone()],
            current: Some(2),
            position_ms: 61_000,
        };
        let answer = remote.save(&queue).await;
        self.succeeded(PART, "save", answer);
        let answer = remote.load().await;
        if let Some(loaded) = self.succeeded(PART, "load", answer) {
            let same = loaded.is_some_and(|saved| saved.queue == queue);
            self.require(same, PART, "the queue came back changed");
        }
        let empty = QueueSnapshot {
            tracks: Vec::new(),
            current: None,
            position_ms: 0,
        };
        let answer = remote.save(&empty).await;
        self.succeeded(PART, "save an empty queue", answer);
        let answer = remote.load().await;
        if let Some(loaded) = self.succeeded(PART, "load", answer) {
            self.require(loaded.is_none(), PART, "an empty queue did not clear it");
        }
        if let Some(before) = before {
            let answer = remote.save(&before.queue).await;
            self.succeeded(PART, "restoring the queue", answer);
        }
    }

    async fn similarity(&mut self, similarity: &dyn Similarity, found: &Found) {
        const PART: &str = "similarity";
        const LIMIT: u32 = 3;
        if let Some(track) = found.first(ItemKind::Track) {
            let answer = similarity.similar_tracks(track, LIMIT).await;
            if let Some(similar) = self.succeeded(PART, "similar_tracks", answer) {
                for one in &similar {
                    self.check_key(PART, &one.track.key, ItemKind::Track);
                }
                let scores: Vec<_> = similar.iter().map(|one| one.score).collect();
                self.scores(&scores, LIMIT);
            }
            let answer = similarity.similar_tracks(&self.foreign(track), LIMIT).await;
            self.failed(PART, "a track of another source", NOT_FOUND, answer);
        }
        if let Some(artist) = found.first(ItemKind::Artist) {
            let answer = similarity.similar_artists(artist, LIMIT).await;
            if let Some(similar) = self.succeeded(PART, "similar_artists", answer) {
                for one in &similar {
                    self.check_key(PART, &one.artist.key, ItemKind::Artist);
                }
                let scores: Vec<_> = similar.iter().map(|one| one.score).collect();
                self.scores(&scores, LIMIT);
            }
            let foreign = self.foreign(artist);
            let answer = similarity.similar_artists(&foreign, LIMIT).await;
            self.failed(PART, "an artist of another source", NOT_FOUND, answer);
        }
    }

    fn scores(&mut self, scores: &[Option<f32>], limit: u32) {
        const PART: &str = "similarity";
        self.require(
            scores.len() <= limit as usize,
            PART,
            "more results than asked for",
        );
        let given: Vec<f32> = scores.iter().copied().flatten().collect();
        let in_range = given.iter().all(|score| (0.0..=1.0).contains(score));
        self.require(in_range, PART, "a score is not between 0 and 1");
        self.require(
            given.is_sorted_by(|a, b| a >= b),
            PART,
            "the best result is not first",
        );
    }
}
