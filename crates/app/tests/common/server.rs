//! A small Subsonic server with real sound in it. Each test file uses only part of it.
#![allow(dead_code)]

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rove_app::NewServer;
use rove_types::Secret;
use serde_json::{Value, json};

pub const USER: &str = "ada";
/// A PNG of one blue pixel.
pub const COVER: &[u8] = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90\x77\x53\xde\x00\x00\x00\x0c\x49\x44\x41\x54\x78\x9c\x63\x60\x60\xf8\x0f\x00\x01\x03\x01\x00\x08\x89\xc2\xec\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";

#[derive(Default)]
struct State {
    /// The salted sign-in of the only right password is not checked: the test says what the server does.
    refuses: AtomicBool,
    /// Cuts every connection without an answer.
    down: AtomicBool,
    /// Does so for everything but music.
    only_streams: AtomicBool,
    sign_ins: AtomicUsize,
    /// The title and the file of each song.
    songs: Mutex<Vec<(String, Vec<u8>)>>,
    /// The songs, albums and artists that are favourites there.
    stars: Mutex<BTreeSet<String>>,
    /// The song and the time of each play that was reported.
    plays: Mutex<Vec<(String, i64)>>,
    playlists: Mutex<Vec<Playlist>>,
    playlist_reads: AtomicUsize,
    /// How long the next answers with the songs of a playlist are held back.
    playlist_waits: Mutex<VecDeque<Duration>>,
    play_answer: Mutex<PlayAnswer>,
    play_tries: AtomicUsize,
    /// Answers this endpoint with a page that no Subsonic server would send.
    garbled: Mutex<Option<&'static str>>,
    /// Where each request for a song began.
    streams: Mutex<Vec<u64>>,
}

/// What happens to the answer once a play was counted.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum PlayAnswer {
    #[default]
    Sent,
    Lost,
    /// The login is refused, and nothing counted.
    Refused,
    /// Comes too late for everyone.
    Held,
}

struct Playlist {
    name: String,
    /// By their places among the songs.
    songs: Vec<usize>,
    /// What the list of all playlists says about the last change.
    changed: usize,
}

impl Playlist {
    fn header(&self, at: usize) -> Value {
        json!({"id": format!("pl{at}"), "name": self.name, "owner": USER, "songCount": self.songs.len(),
            "changed": format!("2027-01-02T09:00:{:02}Z", self.changed), "coverArt": "al-1"})
    }
}

pub struct Server {
    pub url: String,
    state: Arc<State>,
}

impl Server {
    /// With these files of `rove-audio` as songs.
    pub fn start(files: &[&str]) -> Self {
        // The desktop program uses this server as well, from its own folder.
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/audio/tests/fixtures");
        let songs = files.iter().enumerate().map(|(at, file)| {
            (
                format!("Song {at}"),
                std::fs::read(fixtures.join(file)).unwrap(),
            )
        });
        let state = Arc::new(State {
            songs: Mutex::new(songs.collect()),
            ..State::default()
        });
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let shared = Arc::clone(&state);
        // Ends with the test's process.
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let state = Arc::clone(&shared);
                std::thread::spawn(move || {
                    let _ = answer(&state, &stream);
                });
            }
        });
        Self { url, state }
    }

    pub fn login(&self, password: &str) -> NewServer {
        NewServer {
            name: "Home".to_owned(),
            url: self.url.clone(),
            user: USER.to_owned(),
            password: Secret::new(password.to_owned()),
        }
    }

    pub fn refuse(&self, refuses: bool) {
        self.state.refuses.store(refuses, Ordering::SeqCst);
    }

    pub fn take_down(&self, down: bool) {
        self.state.down.store(down, Ordering::SeqCst);
    }

    pub fn only_stream(&self, only: bool) {
        self.state.only_streams.store(only, Ordering::SeqCst);
    }

    pub fn sign_ins(&self) -> usize {
        self.state.sign_ins.load(Ordering::SeqCst)
    }

    pub fn drop_last_song(&self) {
        self.state.songs.lock().unwrap().pop();
    }

    /// Adds a silent song of this length.
    pub fn add_silence(&self, seconds: u32) {
        let mut songs = self.state.songs.lock().unwrap();
        let title = format!("Song {}", songs.len());
        songs.push((title, silence(seconds)));
    }

    pub fn plays(&self) -> Vec<(String, i64)> {
        self.state.plays.lock().unwrap().clone()
    }

    pub fn add_playlist(&self, name: &str, songs: &[usize]) {
        self.state.playlists.lock().unwrap().push(Playlist {
            name: name.to_owned(),
            songs: songs.to_vec(),
            changed: 0,
        });
    }

    /// With `told`, the list of all playlists shows that something changed.
    pub fn change_playlist(&self, at: usize, songs: &[usize], told: bool) {
        let playlist = &mut self.state.playlists.lock().unwrap()[at];
        playlist.songs = songs.to_vec();
        playlist.changed += usize::from(told);
    }

    pub fn drop_last_playlist(&self) {
        self.state.playlists.lock().unwrap().pop();
    }

    /// How often the songs of a playlist were asked for.
    pub fn playlist_reads(&self) -> usize {
        self.state.playlist_reads.load(Ordering::SeqCst)
    }

    pub fn hold_playlist_reads(&self, waits: &[Duration]) {
        self.state.playlist_waits.lock().unwrap().extend(waits);
    }

    pub fn answer_plays(&self, answer: PlayAnswer) {
        *self.state.play_answer.lock().unwrap() = answer;
    }

    /// How often a play was reported, also if it was not understood.
    pub fn play_tries(&self) -> usize {
        self.state.play_tries.load(Ordering::SeqCst)
    }

    pub fn garble(&self, endpoint: Option<&'static str>) {
        *self.state.garbled.lock().unwrap() = endpoint;
    }

    pub fn stars(&self) -> Vec<String> {
        self.state.stars.lock().unwrap().iter().cloned().collect()
    }

    pub fn streams(&self) -> Vec<u64> {
        self.state.streams.lock().unwrap().clone()
    }
}

const SILENCE_BYTES_PER_SECOND: u32 = 16_000;

/// A WAV file with one channel of 16 bits at 8 kHz.
fn silence(seconds: u32) -> Vec<u8> {
    let length = seconds * SILENCE_BYTES_PER_SECOND;
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((length + 36).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    for half in [1_u16, 1] {
        file.extend(half.to_le_bytes());
    }
    file.extend(8000_u32.to_le_bytes());
    file.extend(SILENCE_BYTES_PER_SECOND.to_le_bytes());
    for half in [2_u16, 16] {
        file.extend(half.to_le_bytes());
    }
    file.extend(b"data");
    file.extend(length.to_le_bytes());
    file.resize(44 + length as usize, 0);
    file
}

fn answer(state: &State, mut stream: &TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let (mut length, mut start) = (0, None);
    loop {
        let mut header = String::new();
        reader.read_line(&mut header)?;
        let header = header.trim().to_ascii_lowercase();
        if header.is_empty() {
            break;
        }
        if let Some(value) = header.strip_prefix("content-length: ") {
            length = value.parse().unwrap();
        }
        if let Some(value) = header.strip_prefix("range: bytes=") {
            start = value.trim_end_matches('-').parse::<usize>().ok();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    if state.down.load(Ordering::SeqCst) {
        return Ok(());
    }
    let target = line.split(' ').nth(1).unwrap_or_default();
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let form = String::from_utf8(body).unwrap();
    let values: HashMap<&str, &str> = query
        .split('&')
        .chain(form.split('&'))
        .filter_map(|pair| pair.split_once('='))
        .collect();
    let value = |name: &str| values.get(name).copied().unwrap_or_default();
    let endpoint = path.trim_start_matches("/rest/").trim_end_matches(".view");
    let songs = state.songs.lock().unwrap().clone();
    if state.only_streams.load(Ordering::SeqCst) && endpoint != "stream" {
        return Ok(());
    }
    if endpoint == "scrobble" {
        state.play_tries.fetch_add(1, Ordering::SeqCst);
    }
    if *state.garbled.lock().unwrap() == Some(endpoint) {
        return stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 6\r\nconnection: close\r\n\r\n<html>");
    }

    if endpoint == "stream" && !state.refuses.load(Ordering::SeqCst) {
        let whole = &songs[value("id")[2..].parse::<usize>().unwrap()].1;
        let from = start.unwrap_or(0);
        state.streams.lock().unwrap().push(from as u64);
        let (status, range) = match start {
            Some(from) => (
                "206 Partial Content",
                format!(
                    "content-range: bytes {from}-{}/{}\r\n",
                    whole.len() - 1,
                    whole.len()
                ),
            ),
            None => ("200 OK", String::new()),
        };
        write!(
            stream,
            "HTTP/1.1 {status}\r\ncontent-type: audio/flac\r\naccept-ranges: bytes\r\n{range}content-length: {}\r\nconnection: close\r\n\r\n",
            whole.len() - from
        )?;
        return stream.write_all(&whole[from..]);
    }

    if endpoint == "getCoverArt" && value("id") == "al-1" {
        write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: image/png\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            COVER.len()
        )?;
        return stream.write_all(COVER);
    }

    let song = |at: usize| {
        let (title, file) = &songs[at];
        let silence = file.starts_with(b"RIFF");
        let seconds = if silence {
            file.len() / SILENCE_BYTES_PER_SECOND as usize
        } else {
            1
        };
        let id = format!("so{at}");
        let starred = state.stars.lock().unwrap().contains(&id);
        let starred = starred.then_some("2027-01-02T09:00:00Z");
        json!({"id": id, "starred": starred, "isDir": false, "title": title, "album": "Night Drive",
            "albumId": "al1", "artist": "Mara Voss", "artistId": "ar1", "track": at + 1,
            "size": file.len(), "suffix": "flac", "contentType": "audio/flac", "duration": seconds,
            "samplingRate": 44100, "bitDepth": 16, "channelCount": 2})
    };
    let first_page = |list: &str| value(list) == "0" || value(list).is_empty();
    let payload = match endpoint {
        "getOpenSubsonicExtensions" => {
            json!({"openSubsonicExtensions": [{"name": "songLyrics", "versions": [1]}]})
        }
        "ping" => {
            state.sign_ins.fetch_add(1, Ordering::SeqCst);
            json!({})
        }
        "star" | "unstar" if !state.refuses.load(Ordering::SeqCst) => {
            let id = value("id").to_owned();
            let mut stars = state.stars.lock().unwrap();
            if endpoint == "star" {
                stars.insert(id);
            } else {
                stars.remove(&id);
            }
            json!({})
        }
        "scrobble" if !state.refuses.load(Ordering::SeqCst) && value("submission") == "true" => {
            let play = (value("id").to_owned(), value("time").parse().unwrap());
            let answer = *state.play_answer.lock().unwrap();
            if answer != PlayAnswer::Refused {
                state.plays.lock().unwrap().push(play);
            }
            match answer {
                PlayAnswer::Refused => json!({"error": {"code": 40, "message": "no"}}),
                PlayAnswer::Sent => json!({}),
                PlayAnswer::Lost => return Ok(()),
                PlayAnswer::Held => {
                    std::thread::sleep(Duration::from_secs(60));
                    return Ok(());
                }
            }
        }
        // Only the first song has any.
        "getLyricsBySongId" if value("id") == "so0" => json!({"lyricsList": {"structuredLyrics": [
            {"lang": "en", "synced": false, "line": [{"value": "Without times"}]},
            {"lang": "en", "synced": true, "line": [
                {"start": 0, "value": "First line"}, {"start": 600_000, "value": "Last line"}]},
        ]}}),
        "getLyricsBySongId" => json!({"lyricsList": {}}),
        "getPlaylists" => {
            let playlists = state.playlists.lock().unwrap();
            let all = playlists.iter().enumerate();
            let all: Vec<_> = all.map(|(at, playlist)| playlist.header(at)).collect();
            json!({"playlists": {"playlist": all}})
        }
        "getPlaylist" => {
            let at = value("id")[2..].parse::<usize>().unwrap();
            let answer = {
                let playlist = &state.playlists.lock().unwrap()[at];
                let mut answer = playlist.header(at);
                answer["entry"] = playlist.songs.iter().map(|at| song(*at)).collect();
                answer
            };
            let wait = state.playlist_waits.lock().unwrap().pop_front();
            state.playlist_reads.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(wait.unwrap_or_default());
            json!({"playlist": answer})
        }
        "createPlaylist" | "updatePlaylist" | "deletePlaylist" => {
            let mut playlists = state.playlists.lock().unwrap();
            let id = if endpoint == "updatePlaylist" {
                "playlistId"
            } else {
                "id"
            };
            let at = value(id)
                .strip_prefix("pl")
                .map(|at| at.parse::<usize>().unwrap());
            let all = |name: &str| {
                let pairs = query.split('&').chain(form.split('&'));
                let pairs = pairs.filter_map(|pair| pair.split_once('='));
                let values = pairs.filter(|(known, _)| *known == name);
                values
                    .map(|(_, value)| value.trim_start_matches("so").parse().unwrap())
                    .collect::<Vec<usize>>()
            };
            let name = value("name").replace(['+'], " ").replace("%20", " ");
            match at {
                None => {
                    let playlist = Playlist {
                        name,
                        songs: all("songId"),
                        changed: 0,
                    };
                    let header = playlist.header(playlists.len());
                    playlists.push(playlist);
                    json!({"playlist": header})
                }
                // The names are places, so only the last one can go without renaming others.
                Some(at) if endpoint == "deletePlaylist" && at + 1 == playlists.len() => {
                    playlists.pop();
                    json!({})
                }
                Some(at) if endpoint == "updatePlaylist" && at < playlists.len() => {
                    let playlist = &mut playlists[at];
                    for place in all("songIndexToRemove") {
                        playlist.songs.remove(place);
                    }
                    playlist.songs.extend(all("songIdToAdd"));
                    if !name.is_empty() {
                        playlist.name = name;
                    }
                    playlist.changed += 1;
                    json!({})
                }
                Some(_) => json!({"error": {"code": 70, "message": "not here"}}),
            }
        }
        "search3" => {
            let all: Vec<Value> = (0..songs.len()).map(song).collect();
            let part = |count: &str, offset: &str, all: Vec<Value>| {
                let wanted = value(count) != "0" && first_page(offset);
                if wanted { all } else { Vec::new() }
            };
            json!({"searchResult3": {
                "artist": part("artistCount", "artistOffset", vec![json!({"id": "ar1", "name": "Mara Voss"})]),
                "album": part("albumCount", "albumOffset", vec![json!({"id": "al1", "name": "Night Drive", "coverArt": "al-1",
                    "artist": "Mara Voss", "artistId": "ar1", "songCount": songs.len(), "duration": 1})]),
                "song": part("songCount", "songOffset", all),
            }})
        }
        _ => json!({"error": {"code": 70, "message": "not here"}}),
    };
    let refused = state.refuses.load(Ordering::SeqCst) && endpoint != "getOpenSubsonicExtensions";
    let mut inner = if refused {
        json!({"error": {"code": 40, "message": "Wrong username or password"}})
    } else {
        payload
    };
    let failed = inner.get("error").is_some();
    inner["status"] = if failed { "failed" } else { "ok" }.into();
    inner["version"] = "1.16.1".into();
    inner["type"] = "test".into();
    inner["openSubsonic"] = true.into();
    let body = json!({"subsonic-response": inner}).to_string();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}
