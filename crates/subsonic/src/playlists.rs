//! Playlists kept on the server.

use rove_provider::{ErrorKind, Fut, PlaylistEdit, Playlists, ProviderError};
use rove_types::{ItemKey, ItemKind, Playlist, Track};

use crate::client::{Method, Parameters, bad};
use crate::{SubsonicProvider, map, wire};

/// Without forms, the songs travel in the address, which servers and proxies cut off at about 8 kB.
const SONGS_PER_ADDRESS: usize = 100;

impl SubsonicProvider {
    fn header(&self, from: wire::Playlist) -> Option<Playlist> {
        map::playlist(self.source(), self.client.user(), from)
    }

    async fn playlists(&self) -> Result<Vec<Playlist>, ProviderError> {
        let reply = self.client.call("getPlaylists", &[]).await?;
        let list = reply.playlists.unwrap_or_default().playlist.into_iter();
        Ok(list.filter_map(|from| self.header(from)).collect())
    }

    async fn playlist_tracks(&self, playlist: &ItemKey) -> Result<Vec<Track>, ProviderError> {
        self.check_playlist(playlist)?;
        let parameters = [("id", &*playlist.remote_id)];
        let reply = self.client.call("getPlaylist", &parameters).await?;
        let found = reply.playlist.ok_or(bad("no playlist in the answer"))?;
        let songs = found.entry.into_iter();
        Ok(songs
            .filter_map(|song| map::track(self.source(), song))
            .collect())
    }

    async fn create_playlist(
        &self,
        name: &str,
        tracks: &[ItemKey],
    ) -> Result<Playlist, ProviderError> {
        self.check_tracks(tracks)?;
        let (first, rest) = tracks.split_at(self.songs_at_once().await?.min(tracks.len()));
        let mut parameters = vec![("name", name)];
        parameters.extend(songs("songId", first));
        let reply = self.client.add("createPlaylist", &parameters).await?;
        let created = match reply.playlist.and_then(|from| self.header(from)) {
            Some(created) => created,
            // Before version 1.14 of the API, the server only says that it is done.
            None => (self.playlists().await?.into_iter())
                .filter(|playlist| playlist.name == name)
                .max_by_key(|playlist| playlist.updated_ms)
                .ok_or(bad("the new playlist is not listed"))?,
        };
        self.append(&created.key, rest).await?;
        Ok(created)
    }

    async fn edit_playlist(
        &self,
        playlist: &ItemKey,
        edit: PlaylistEdit,
    ) -> Result<(), ProviderError> {
        self.check_playlist(playlist)?;
        self.check_tracks(&edit.append)?;
        let id = &*playlist.remote_id;
        let public = edit.public.map(|public| public.to_string());
        let header = [
            ("name", &edit.name),
            ("comment", &edit.comment),
            ("public", &public),
        ];
        let header = header
            .iter()
            .filter_map(|(name, value)| Some((*name, value.as_deref()?)));
        let header: Vec<_> = header.collect();
        if !header.is_empty() {
            let parameters = [&[("playlistId", id)], &*header].concat();
            self.update(&parameters).await?;
        }
        // From the end, so that what is left keeps its position between two requests.
        let mut places = edit.remove;
        places.sort_unstable_by(|a, b| b.cmp(a));
        places.dedup();
        let places: Vec<_> = places.iter().map(u32::to_string).collect();
        for part in places.chunks(self.songs_at_once().await?) {
            let mut parameters = vec![("playlistId", id)];
            parameters.extend(part.iter().map(|place| ("songIndexToRemove", &**place)));
            self.update(&parameters).await?;
        }
        self.append(playlist, &edit.append).await
    }

    async fn replace_playlist(
        &self,
        playlist: &ItemKey,
        tracks: &[ItemKey],
    ) -> Result<(), ProviderError> {
        self.check_playlist(playlist)?;
        self.check_tracks(tracks)?;
        if tracks.is_empty() {
            // Servers take a list without songs for "leave them as they are".
            let count = self.playlist_tracks(playlist).await?.len();
            let edit = PlaylistEdit {
                remove: (0..).take(count).collect(),
                ..PlaylistEdit::default()
            };
            return self.edit_playlist(playlist, edit).await;
        }
        let (first, rest) = tracks.split_at(self.songs_at_once().await?.min(tracks.len()));
        let mut parameters = vec![("playlistId", &*playlist.remote_id)];
        parameters.extend(songs("songId", first));
        self.client.call("createPlaylist", &parameters).await?;
        self.append(playlist, rest).await
    }

    async fn append(&self, playlist: &ItemKey, tracks: &[ItemKey]) -> Result<(), ProviderError> {
        for part in tracks.chunks(self.songs_at_once().await?) {
            let mut parameters = vec![("playlistId", &*playlist.remote_id)];
            parameters.extend(songs("songIdToAdd", part));
            self.update(&parameters).await?;
        }
        Ok(())
    }

    /// Not repeated: a second removal would hit other songs.
    async fn update(&self, parameters: Parameters<'_>) -> Result<(), ProviderError> {
        let done = self.client.add("updatePlaylist", parameters).await;
        done.map(drop)
    }

    async fn delete_playlist(&self, playlist: &ItemKey) -> Result<(), ProviderError> {
        self.check_playlist(playlist)?;
        let parameters = [("id", &*playlist.remote_id)];
        let done = self.client.add("deletePlaylist", &parameters).await;
        done.map(drop)
    }

    fn check_playlist(&self, key: &ItemKey) -> Result<(), ProviderError> {
        if key.kind != ItemKind::Playlist {
            return Err(ErrorKind::NotFound.into());
        }
        self.check_key(key)
    }

    fn check_tracks(&self, tracks: &[ItemKey]) -> Result<(), ProviderError> {
        tracks.iter().try_for_each(|track| {
            if track.kind != ItemKind::Track {
                return Err(ErrorKind::NotFound.into());
            }
            self.check_key(track)
        })
    }

    async fn songs_at_once(&self) -> Result<usize, ProviderError> {
        Ok(match self.client.method().await? {
            Method::Form => usize::MAX,
            Method::Address => SONGS_PER_ADDRESS,
        })
    }
}

fn songs<'a>(
    name: &'static str,
    tracks: &'a [ItemKey],
) -> impl Iterator<Item = (&'static str, &'a str)> {
    tracks.iter().map(move |track| (name, &*track.remote_id))
}

impl Playlists for SubsonicProvider {
    fn list(&self) -> Fut<'_, Vec<Playlist>> {
        Box::pin(self.playlists())
    }

    fn tracks<'a>(&'a self, playlist: &'a ItemKey) -> Fut<'a, Vec<Track>> {
        Box::pin(self.playlist_tracks(playlist))
    }

    fn create<'a>(&'a self, name: &'a str, tracks: &'a [ItemKey]) -> Fut<'a, Playlist> {
        Box::pin(self.create_playlist(name, tracks))
    }

    fn edit<'a>(&'a self, playlist: &'a ItemKey, edit: PlaylistEdit) -> Fut<'a, ()> {
        Box::pin(self.edit_playlist(playlist, edit))
    }

    fn replace_tracks<'a>(&'a self, playlist: &'a ItemKey, tracks: &'a [ItemKey]) -> Fut<'a, ()> {
        Box::pin(self.replace_playlist(playlist, tracks))
    }

    fn delete<'a>(&'a self, playlist: &'a ItemKey) -> Fut<'a, ()> {
        Box::pin(self.delete_playlist(playlist))
    }
}
