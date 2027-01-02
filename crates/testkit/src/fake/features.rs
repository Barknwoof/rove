//! The optional parts.

use rove_provider::{
    ErrorKind, Favourites, Fut, LyricsSource, PlayReport, PlayReports, PlayingNow, PlaylistEdit,
    Playlists, ProviderError, QueueSnapshot, Ratings, RemoteQueue, SavedQueue, Search, SearchHits,
    SearchLimits, SimilarArtist, SimilarTrack, Similarity,
};
use rove_types::{Artist, Item, ItemKey, ItemKind, LyricLine, Lyrics, Playlist, Rating, Track};

use super::{Call, FakeProvider, State};

type Outcome<T> = Result<T, ProviderError>;

fn size(limit: u32) -> usize {
    usize::try_from(limit).unwrap_or(usize::MAX)
}

fn count(length: usize) -> Option<u32> {
    u32::try_from(length).ok()
}

impl State {
    fn track(&self, key: &ItemKey) -> Outcome<Track> {
        match self.item(key) {
            Some(Item::Track(track)) => Ok(track.as_ref().clone()),
            _ => Err(ErrorKind::NotFound.into()),
        }
    }

    fn tracks(&self) -> impl Iterator<Item = &Track> {
        self.items.values().filter_map(|item| match item {
            Item::Track(track) => Some(track.as_ref()),
            _ => None,
        })
    }

    fn all_known(&self, tracks: &[ItemKey]) -> Outcome<()> {
        tracks.iter().try_for_each(|key| self.track(key).map(drop))
    }

    fn playlist(&mut self, key: &ItemKey) -> Outcome<&mut (Playlist, Vec<ItemKey>)> {
        let mut playlists = self.library.playlists.iter_mut();
        let found = playlists.find(|(playlist, _)| playlist.key == *key);
        found.ok_or(ErrorKind::NotFound.into())
    }

    /// Changes a stored item and lets the next change run report it.
    fn change(&mut self, key: &ItemKey, change: impl FnOnce(&mut Item)) -> Outcome<()> {
        let mut item = self.item(key).cloned().ok_or(ErrorKind::NotFound)?;
        change(&mut item);
        self.put(item);
        Ok(())
    }
}

impl Search for FakeProvider {
    fn search<'a>(&'a self, text: &'a str, limits: SearchLimits) -> Fut<'a, SearchHits> {
        self.answer(Call::Search, move |garbage| {
            let text = text.to_lowercase();
            let mut hits = SearchHits::default();
            for item in self.state().items.values() {
                let fits = |name: &str| garbage || name.to_lowercase().contains(&text);
                match item {
                    Item::Track(track) if fits(&track.title) => {
                        hits.tracks.push(track.as_ref().clone());
                    }
                    Item::Album(album) if fits(&album.title) => {
                        hits.albums.push(album.as_ref().clone());
                    }
                    Item::Artist(artist) if fits(&artist.name) => {
                        hits.artists.push(artist.as_ref().clone());
                    }
                    _ => {}
                }
            }
            if !garbage {
                hits.tracks.truncate(size(limits.tracks));
                hits.albums.truncate(size(limits.albums));
                hits.artists.truncate(size(limits.artists));
            }
            Ok(hits)
        })
    }
}

impl Favourites for FakeProvider {
    fn set_favourite<'a>(&'a self, item: &'a ItemKey, favourite: bool) -> Fut<'a, ()> {
        self.answer(Call::SetFavourite, move |garbage| {
            if garbage {
                return Ok(());
            }
            let now = self.clock.now_ms();
            self.state().change(item, |item| {
                let starred = match item {
                    Item::Track(track) => &mut track.starred_ms,
                    Item::Album(album) => &mut album.starred_ms,
                    Item::Artist(artist) => &mut artist.starred_ms,
                };
                // A repeated call keeps the first time.
                *starred = favourite.then(|| starred.unwrap_or(now));
            })
        })
    }
}

impl Ratings for FakeProvider {
    fn set_rating<'a>(&'a self, item: &'a ItemKey, rating: Option<Rating>) -> Fut<'a, ()> {
        self.answer(Call::SetRating, move |garbage| {
            if garbage {
                return Ok(());
            }
            self.state().change(item, |item| match item {
                Item::Track(track) => track.rating = rating,
                Item::Album(album) => album.rating = rating,
                Item::Artist(artist) => artist.rating = rating,
            })
        })
    }
}

impl Playlists for FakeProvider {
    fn list(&self) -> Fut<'_, Vec<Playlist>> {
        self.answer(Call::ListPlaylists, |garbage| {
            let state = self.state();
            let playlists = state.library.playlists.iter();
            let mut list: Vec<_> = playlists.map(|(playlist, _)| playlist.clone()).collect();
            if garbage {
                for playlist in &mut list {
                    playlist.key.kind = ItemKind::Track;
                }
            }
            Ok(list)
        })
    }

    fn tracks<'a>(&'a self, playlist: &'a ItemKey) -> Fut<'a, Vec<Track>> {
        self.answer(Call::PlaylistTracks, move |garbage| {
            let mut state = self.state();
            let mut members = state.playlist(playlist)?.1.clone();
            if garbage {
                members.sort();
                members.dedup();
            }
            // A track that is gone from the library leaves its playlists.
            let tracks = members.iter().filter_map(|key| state.track(key).ok());
            Ok(tracks.collect())
        })
    }

    fn create<'a>(&'a self, name: &'a str, tracks: &'a [ItemKey]) -> Fut<'a, Playlist> {
        self.answer(Call::CreatePlaylist, move |garbage| {
            let mut state = self.state();
            state.all_known(tracks)?;
            state.created += 1;
            let id = format!("new-{}", state.created);
            let playlist = Playlist {
                key: state.library.key(ItemKind::Playlist, &id),
                name: name.to_owned(),
                comment: None,
                track_count: count(tracks.len()),
                updated_ms: Some(self.clock.now_ms()),
                editable: true,
                public: Some(false),
                artwork: None,
            };
            if !garbage {
                let stored = (playlist.clone(), tracks.to_vec());
                state.library.playlists.push(stored);
            }
            Ok(playlist)
        })
    }

    fn edit<'a>(&'a self, playlist: &'a ItemKey, edit: PlaylistEdit) -> Fut<'a, ()> {
        self.answer(Call::EditPlaylist, move |garbage| {
            if garbage {
                return Ok(());
            }
            let now = self.clock.now_ms();
            let mut state = self.state();
            state.all_known(&edit.append)?;
            let (header, members) = state.playlist(playlist)?;
            let length = members.len();
            if edit.remove.iter().any(|&position| size(position) >= length) {
                return Err(ErrorKind::NotFound.into());
            }
            let mut position = 0;
            members.retain(|_| {
                let kept = !edit.remove.iter().any(|&removed| size(removed) == position);
                position += 1;
                kept
            });
            members.extend(edit.append);
            if let Some(name) = edit.name {
                header.name = name;
            }
            if let Some(comment) = edit.comment {
                header.comment = Some(comment);
            }
            header.public = edit.public.or(header.public);
            header.track_count = count(members.len());
            header.updated_ms = Some(now);
            Ok(())
        })
    }

    fn replace_tracks<'a>(&'a self, playlist: &'a ItemKey, tracks: &'a [ItemKey]) -> Fut<'a, ()> {
        self.answer(Call::ReplaceTracks, move |garbage| {
            if garbage {
                return Ok(());
            }
            let now = self.clock.now_ms();
            let mut state = self.state();
            state.all_known(tracks)?;
            let (header, members) = state.playlist(playlist)?;
            *members = tracks.to_vec();
            header.track_count = count(tracks.len());
            header.updated_ms = Some(now);
            Ok(())
        })
    }

    fn delete<'a>(&'a self, playlist: &'a ItemKey) -> Fut<'a, ()> {
        self.answer(Call::DeletePlaylist, move |garbage| {
            if garbage {
                return Ok(());
            }
            let mut state = self.state();
            state.playlist(playlist)?;
            let playlists = &mut state.library.playlists;
            playlists.retain(|(header, _)| header.key != *playlist);
            Ok(())
        })
    }
}

impl LyricsSource for FakeProvider {
    fn lyrics<'a>(&'a self, track: &'a ItemKey) -> Fut<'a, Vec<Lyrics>> {
        self.answer(Call::Lyrics, move |garbage| {
            let state = self.state();
            state.track(track)?;
            if garbage {
                let line = LyricLine {
                    start_ms: None,
                    text: "no time".to_owned(),
                };
                return Ok(vec![Lyrics {
                    lang: None,
                    synced: true,
                    lines: vec![line],
                }]);
            }
            let lyrics = state.library.lyrics.get(&track.remote_id);
            Ok(lyrics.cloned().unwrap_or_default())
        })
    }
}

impl PlayReports for FakeProvider {
    fn playing_now(&self, status: PlayingNow) -> Fut<'_, ()> {
        self.answer(Call::PlayingNow, move |garbage| {
            if garbage {
                return Ok(());
            }
            let mut state = self.state();
            state.track(&status.track)?;
            state.playing.push(status);
            Ok(())
        })
    }

    fn submit<'a>(&'a self, plays: &'a [PlayReport]) -> Fut<'a, ()> {
        self.answer(Call::SubmitPlays, move |garbage| {
            if garbage {
                return Ok(());
            }
            let mut state = self.state();
            // All or nothing.
            for play in plays {
                state.track(&play.track)?;
            }
            state.plays.extend_from_slice(plays);
            Ok(())
        })
    }
}

impl RemoteQueue for FakeProvider {
    fn load(&self) -> Fut<'_, Option<SavedQueue>> {
        self.answer(Call::LoadQueue, |garbage| {
            let mut queue = self.state().queue.clone();
            if garbage && let Some(saved) = &mut queue {
                saved.queue.current = Some(u32::MAX);
            }
            Ok(queue)
        })
    }

    fn save<'a>(&'a self, queue: &'a QueueSnapshot) -> Fut<'a, ()> {
        self.answer(Call::SaveQueue, move |garbage| {
            if garbage {
                return Ok(());
            }
            let mut state = self.state();
            state.all_known(&queue.tracks)?;
            state.queue = (!queue.tracks.is_empty()).then(|| SavedQueue {
                queue: queue.clone(),
                changed_ms: Some(self.clock.now_ms()),
                changed_by: Some("Rove".to_owned()),
            });
            Ok(())
        })
    }
}

/// Falls from 1 towards 0. Garbage rises and leaves the range.
fn score(place: usize, garbage: bool) -> Option<f32> {
    let place = u16::try_from(place).map_or(f32::MAX, f32::from);
    Some(if garbage {
        2.0 + place
    } else {
        1.0 / (1.0 + place)
    })
}

impl Similarity for FakeProvider {
    /// Every other track in the order of the library.
    fn similar_tracks<'a>(&'a self, track: &'a ItemKey, limit: u32) -> Fut<'a, Vec<SimilarTrack>> {
        self.answer(Call::SimilarTracks, move |garbage| {
            let state = self.state();
            state.track(track)?;
            let others = state.tracks().filter(|other| other.key != *track);
            let similar = |(place, other): (usize, &Track)| SimilarTrack {
                track: other.clone(),
                score: score(place, garbage),
            };
            Ok(others.take(size(limit)).enumerate().map(similar).collect())
        })
    }

    /// Every other artist in the order of the library.
    fn similar_artists<'a>(
        &'a self,
        artist: &'a ItemKey,
        limit: u32,
    ) -> Fut<'a, Vec<SimilarArtist>> {
        self.answer(Call::SimilarArtists, move |garbage| {
            let state = self.state();
            if !matches!(state.item(artist), Some(Item::Artist(_))) {
                return Err(ErrorKind::NotFound.into());
            }
            let others = state.items.values().filter_map(|item| match item {
                Item::Artist(other) if other.key != *artist => Some(other.as_ref()),
                _ => None,
            });
            let similar = |(place, other): (usize, &Artist)| SimilarArtist {
                artist: other.clone(),
                score: score(place, garbage),
            };
            Ok(others.take(size(limit)).enumerate().map(similar).collect())
        })
    }
}
