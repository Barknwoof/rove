//! Walks a folder and turns what it finds into catalogue items.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rove_types::{
    Album, AlbumRef, Artist, ArtistCredit, AudioFormat, CreditRole, Item, ItemKey, ItemKind,
    SourceId, Track,
};

use crate::tags::{self, Tags};

#[derive(Debug, Default)]
pub struct Scan {
    /// Artists first, then albums, then tracks, which is the order they must be stored in.
    pub items: Vec<Item>,
    /// Files that look like music and could not be read.
    pub unreadable: usize,
    /// The files and folders that are there and could not be read, by their path from the root. What was known of
    /// them still holds.
    pub unread: Vec<String>,
}

/// Joins the parts of a name that stands for an album. It cannot occur in a tag.
const SEPARATOR: char = '\u{1f}';
/// Deeper than this is a loop or not a music folder.
const DEPTH: usize = 32;

/// The endings of the files that can be played.
const ENDINGS: [&str; 7] = ["flac", "m4a", "mp3", "oga", "ogg", "opus", "wav"];

/// Every music file under `folder`. Links to folders are not followed, so there are no loops. What cannot be read goes
/// to `unread`.
fn files(
    folder: &Path,
    depth: usize,
    found: &mut Vec<PathBuf>,
    unread: &mut Vec<PathBuf>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            unread.push(path);
            continue;
        };
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            if depth < DEPTH {
                // One folder that cannot be read must not hide the rest.
                if files(&path, depth + 1, found, unread).is_err() {
                    unread.push(path);
                }
            }
        } else if path.extension().is_some_and(|extension| {
            ENDINGS
                .iter()
                .any(|ending| extension.eq_ignore_ascii_case(ending))
        }) {
            found.push(path);
        }
    }
    Ok(())
}

/// The name of a file within its source: the path from the root, with `/` on every system.
fn remote_id(root: &Path, path: &Path) -> Option<String> {
    let parts: Option<Vec<&str>> = path
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|part| part.as_os_str().to_str())
        .collect();
    Some(parts?.join("/"))
}

fn is_gone(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

fn modified_ms(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    i64::try_from(modified.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

struct Collector<'a> {
    source: &'a SourceId,
    seen: HashSet<ItemKey>,
    artists: Vec<Item>,
    albums: Vec<Item>,
    tracks: Vec<Item>,
}

impl Collector<'_> {
    fn artist(&mut self, name: &str) -> ItemKey {
        let key = ItemKey::new(self.source.clone(), ItemKind::Artist, name);
        if self.seen.insert(key.clone()) {
            let artist = Artist::new(key.clone(), name);
            self.artists.push(Item::Artist(Box::new(artist)));
        }
        key
    }

    fn add(&mut self, id: String, path: &Path, tags: Tags) {
        let file_name = path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned());
        let title = tags.title.or(file_name).unwrap_or_default();
        let artist = tags.artist.clone().unwrap_or_default();
        let album_artist = tags.album_artist.or(tags.artist).unwrap_or_default();
        let credit = |key: ItemKey, name: &str| ArtistCredit {
            key: Some(key),
            name: name.to_owned(),
            role: CreditRole::Main,
        };
        let album = tags.album.map(|album| {
            let remote = format!("{album_artist}{SEPARATOR}{album}");
            let key = ItemKey::new(self.source.clone(), ItemKind::Album, remote);
            if self.seen.insert(key.clone()) {
                let mut new = Album::new(key.clone(), &album, &album_artist);
                new.year = tags.year;
                if !album_artist.is_empty() {
                    let artist_key = self.artist(&album_artist);
                    new.credits = vec![credit(artist_key, &album_artist)];
                }
                self.albums.push(Item::Album(Box::new(new)));
            }
            AlbumRef { key, title: album }
        });
        let credits = if artist.is_empty() {
            Vec::new()
        } else {
            vec![credit(self.artist(&artist), &artist)]
        };
        let key = ItemKey::new(self.source.clone(), ItemKind::Track, id.clone());
        let modified = modified_ms(path);
        let track = Track {
            album,
            credits,
            disc: tags.disc.filter(|disc| *disc > 0).unwrap_or(1),
            number: tags.number,
            duration_ms: tags.duration_ms,
            year: tags.year,
            genres: tags.genres,
            format: AudioFormat {
                codec: Some(tags.codec.to_owned()),
                sample_rate_hz: tags.sample_rate_hz,
                bit_depth: tags.bit_depth,
                channels: tags.channels,
                size_bytes: std::fs::metadata(path).ok().map(|data| data.len()),
                bitrate_kbps: None,
            },
            path: Some(id),
            modified_ms: modified,
            added_ms: modified,
            ..Track::new(key, title, artist)
        };
        self.tracks.push(Item::Track(Box::new(track)));
    }
}

/// Reads the whole folder. It blocks for as long as that takes. Fails only if the folder itself cannot be read.
pub fn scan(source: &SourceId, root: &Path) -> std::io::Result<Scan> {
    let (mut found, mut unread) = (Vec::new(), Vec::new());
    files(root, 0, &mut found, &mut unread)?;
    found.sort();
    let mut collector = Collector {
        source,
        seen: HashSet::new(),
        artists: Vec::new(),
        albums: Vec::new(),
        tracks: Vec::new(),
    };
    let mut unreadable = 0;
    for path in found {
        match (remote_id(root, &path), tags::read(&path)) {
            (Some(id), Some(tags)) => collector.add(id, &path, tags),
            _ => {
                unreadable += 1;
                unread.push(path);
            }
        }
    }
    // What was deleted a moment ago is not there any more.
    unread.retain(|path| !is_gone(path));
    let unread = unread.iter().filter_map(|path| remote_id(root, path));
    let mut items = collector.artists;
    items.extend(collector.albums);
    items.extend(collector.tracks);
    Ok(Scan {
        items,
        unreadable,
        unread: unread.collect(),
    })
}
