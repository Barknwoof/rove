//! Playlists: reading those that exist, and changing one that the suite makes for itself.

use rove_provider::{ErrorKind, PlaylistEdit, Playlists, ProviderError};
use rove_types::{ItemKey, ItemKind, Playlist, Track};

use super::{Found, Suite};

const PART: &str = "playlists";
const NAME: &str = "Rove contract test";

impl Suite<'_> {
    pub(super) async fn playlists(&mut self, playlists: &dyn Playlists, found: &Found) {
        let missing = self.missing(ItemKind::Playlist);
        let foreign = self.foreign(&missing);
        for (call, key) in [
            ("a missing playlist", &missing),
            ("another source", &foreign),
        ] {
            let answer = playlists.tracks(key).await;
            self.failed(PART, call, ErrorKind::NotFound, answer);
        }
        let list = playlists.list().await;
        for playlist in self.succeeded(PART, "list", list).unwrap_or_default() {
            self.check_key(PART, &playlist.key, ItemKind::Playlist);
        }
        if !self.options.writes {
            return self.skip(PART, "changes need `writes`");
        }
        let tracks: Vec<_> = found.keys(ItemKind::Track).take(3).cloned().collect();
        let [a, b, c] = tracks.as_slice() else {
            return self.skip(PART, "changes need three tracks");
        };
        let foreign = [self.foreign(a)];
        let answer = playlists.create(NAME, &foreign).await;
        self.failed(PART, "a foreign track", ErrorKind::NotFound, answer);

        let twice = [a.clone(), b.clone(), a.clone()];
        let answer = playlists.create(NAME, &twice).await;
        let Some(created) = self.succeeded(PART, "create", answer) else {
            return;
        };
        self.check_key(PART, &created.key, ItemKind::Playlist);
        self.require(created.name == NAME, PART, "create changed the name");
        self.changes_to(playlists, &created, [a, b, c]).await;
        // Also after a broken rule, so that no playlist is left behind.
        let answer = playlists.delete(&created.key).await;
        self.succeeded(PART, "delete", answer);
        let answer = playlists.tracks(&created.key).await;
        self.failed(PART, "a deleted playlist", ErrorKind::NotFound, answer);
    }

    async fn changes_to(
        &mut self,
        playlists: &dyn Playlists,
        created: &Playlist,
        [a, b, c]: [&ItemKey; 3],
    ) {
        let key = &created.key;
        let answer = playlists.tracks(key).await;
        self.members("create", answer, &[a, b, a]);

        // Positions count before the removals, and the new track comes after them.
        let edit = PlaylistEdit {
            name: Some(format!("{NAME} 2")),
            comment: None,
            public: None,
            remove: vec![0, 1],
            append: vec![c.clone()],
        };
        let answer = playlists.edit(key, edit).await;
        self.succeeded(PART, "edit", answer);
        let answer = playlists.tracks(key).await;
        self.members("edit", answer, &[a, c]);
        let list = playlists.list().await;
        let list = self.succeeded(PART, "list", list).unwrap_or_default();
        let listed = list.iter().find(|playlist| playlist.key == *key);
        self.require(
            listed.is_some_and(|playlist| playlist.name == format!("{NAME} 2")),
            PART,
            "a new playlist is not listed under its name",
        );

        // Private again at the end. A server may not say what it is.
        for public in [true, false] {
            let edit = PlaylistEdit {
                public: Some(public),
                ..PlaylistEdit::default()
            };
            let answer = playlists.edit(key, edit).await;
            self.succeeded(PART, "edit", answer);
            let list = playlists.list().await;
            let list = self.succeeded(PART, "list", list).unwrap_or_default();
            let listed = list.iter().find(|playlist| playlist.key == *key);
            self.require(
                listed.is_some_and(|playlist| playlist.public.is_none_or(|now| now == public)),
                PART,
                "a playlist is not as private or public as it was made",
            );
        }

        let order = [c.clone(), b.clone(), c.clone(), a.clone()];
        let answer = playlists.replace_tracks(key, &order).await;
        self.succeeded(PART, "replace_tracks", answer);
        let answer = playlists.tracks(key).await;
        self.members("replace_tracks", answer, &[c, b, c, a]);
    }

    fn members(
        &mut self,
        after: &str,
        answer: Result<Vec<Track>, ProviderError>,
        expected: &[&ItemKey],
    ) {
        let Some(tracks) = self.succeeded(PART, "tracks", answer) else {
            return;
        };
        let keys: Vec<_> = tracks.iter().map(|track| &track.key).collect();
        if keys != expected {
            let count = keys.len();
            let what = format!("wrong tracks or order after {after} ({count} tracks)");
            self.broken(PART, what);
        }
    }
}
