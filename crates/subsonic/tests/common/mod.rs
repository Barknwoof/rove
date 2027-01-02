//! A server with a small library that speaks the Subsonic API. The records have the shape of
//! Navidrome 0.66, for invented music.
#![allow(dead_code, clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use md5::{Digest, Md5};
use rove_net::ClientConfig;
use rove_subsonic::{Login, SubsonicProvider};
use rove_types::{Secret, SourceId};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub const USER: &str = "canary-user";
pub const PASSWORD: &str = "canary-pässword";
pub const API_KEY: &str = "canary-key";

/// What kind of server it is.
#[derive(Clone, Default)]
pub struct Kind {
    /// Knows the extensions and answers an empty search with everything.
    pub open: bool,
    pub extensions: Vec<&'static str>,
    /// Asks for a login before it tells its extensions.
    pub private_extensions: bool,
    /// Gives at most this many items, whatever is asked. 0 is no limit.
    pub page_cap: usize,
    /// Ignores the offset.
    pub stuck: bool,
    /// Says it is open, but finds nothing with an empty search.
    pub no_empty_search: bool,
    /// Tells when it last scanned its folders, as Navidrome does.
    pub last_scan: Option<Arc<Mutex<&'static str>>>,
    /// Ignores byte ranges.
    pub no_ranges: bool,
}

impl Kind {
    pub fn plain() -> Self {
        Self::default()
    }

    pub fn open() -> Self {
        Self {
            open: true,
            extensions: vec![
                "formPost",
                "transcodeOffset",
                "apiKeyAuthentication",
                "playbackReport",
                "songLyrics",
            ],
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    pub endpoint: String,
    /// The path and query as sent.
    pub target: String,
    /// Of a name that comes several times, the last one.
    pub values: HashMap<String, String>,
    pub pairs: Vec<(String, String)>,
    pub range: Option<u64>,
}

/// What the account changed: the star and the rating of each item, and the playlists.
#[derive(Default)]
struct Marks {
    stars: HashMap<String, bool>,
    ratings: HashMap<String, u8>,
    playlists: Vec<Playlist>,
    last: usize,
}

struct Playlist {
    id: String,
    name: String,
    songs: Vec<String>,
}

impl Marks {
    /// `None` is the error for something that is not there.
    fn playlist(&mut self, kind: &Kind, seen: &Seen) -> Option<Value> {
        let all = |name: &str| {
            let pairs = seen.pairs.iter().filter(|(known, _)| known == name);
            pairs.map(|(_, value)| value.clone()).collect::<Vec<_>>()
        };
        let one = |name: &str| all(name).pop();
        let id = one("playlistId").or(one("id"));
        let at = id.map(|id| self.playlists.iter().position(|list| list.id == id));
        let header = |list: &Playlist| {
            json!({"id": list.id, "name": list.name, "owner": USER, "public": false,
                "songCount": list.songs.len(), "changed": "2027-01-02T09:00:00Z"})
        };
        match (seen.endpoint.as_str(), at) {
            ("getPlaylists", _) => {
                let mut list: Vec<_> = self.playlists.iter().map(header).collect();
                list.push(
                    json!({"id": "pl-other", "name": "Theirs", "owner": "bo", "songCount": "1",
                    "comment": "", "coverArt": "al-al1", "changed": "2027-01-02T09:00:00Z"}),
                );
                list.push(
                    json!({"id": "pl-smart", "name": "Smart", "owner": USER, "readonly": true}),
                );
                Some(json!({"playlists": {"playlist": list}}))
            }
            ("getPlaylist", Some(Some(at))) => {
                let mut list = header(&self.playlists[at]);
                let songs = self.playlists[at].songs.iter().map(|id| {
                    let mut songs = songs().into_iter();
                    let found = songs.find(|song| song["id"] == *id.as_str());
                    // Any other id is that of a film, which some servers allow in a playlist.
                    found.unwrap_or_else(|| json!({"id": id, "title": id, "isVideo": true}))
                });
                list["entry"] = songs.collect();
                Some(json!({"playlist": list}))
            }
            ("createPlaylist", None) => {
                self.last += 1;
                let list = Playlist {
                    id: format!("pl{}", self.last),
                    name: one("name")?,
                    songs: all("songId"),
                };
                let answer = header(&list);
                self.playlists.push(list);
                Some(if kind.open {
                    json!({"playlist": answer})
                } else {
                    json!({})
                })
            }
            ("createPlaylist", Some(Some(at))) => {
                let songs = all("songId");
                if !songs.is_empty() {
                    self.playlists[at].songs = songs;
                }
                Some(json!({}))
            }
            ("updatePlaylist", Some(Some(at))) => {
                let list = &mut self.playlists[at];
                let gone: Vec<usize> = (all("songIndexToRemove").iter())
                    .map(|place| place.parse().unwrap())
                    .collect();
                let mut place = 0;
                list.songs.retain(|_| {
                    place += 1;
                    !gone.contains(&(place - 1))
                });
                list.songs.extend(all("songIdToAdd"));
                list.name = one("name").unwrap_or_else(|| list.name.clone());
                Some(json!({}))
            }
            ("deletePlaylist", Some(Some(at))) => {
                self.playlists.remove(at);
                Some(json!({}))
            }
            _ => None,
        }
    }
}

impl Marks {
    fn on(&self, mut items: Vec<Value>) -> Vec<Value> {
        for item in &mut items {
            let id = item["id"].as_str().unwrap().to_owned();
            match self.stars.get(&id) {
                Some(true) => item["starred"] = "2027-01-02T09:00:00Z".into(),
                Some(false) => drop(item.as_object_mut().unwrap().remove("starred")),
                None => {}
            }
            if let Some(rating) = self.ratings.get(&id) {
                item["userRating"] = (*rating).into();
            }
        }
        items
    }
}

pub struct Server {
    pub url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    pub async fn start(kind: Kind) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/music/", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let log = seen.clone();
        let marks: Arc<Mutex<Marks>> = Arc::default();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let (kind, log, marks) = (kind.clone(), log.clone(), marks.clone());
                tokio::spawn(async move {
                    while let Some(request) = read_request(&mut stream).await {
                        log.lock().unwrap().push(request.clone());
                        let reply = answer(&kind, &request, &mut marks.lock().unwrap());
                        if stream.write_all(&reply).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });
        Self { url, seen }
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    pub fn count(&self, endpoint: &str) -> usize {
        let seen = self.seen.lock().unwrap();
        seen.iter().filter(|seen| seen.endpoint == endpoint).count()
    }

    pub fn provider(&self) -> SubsonicProvider {
        self.provider_with(password(PASSWORD))
    }

    pub fn provider_with(&self, login: Login) -> SubsonicProvider {
        provider(&self.url, login)
    }
}

pub fn password(password: &str) -> Login {
    Login::Password {
        user: USER.to_owned(),
        password: Secret::new(password.to_owned()),
    }
}

pub fn provider(url: &str, login: Login) -> SubsonicProvider {
    let mut http = ClientConfig::new("home");
    http.use_env_proxy = false;
    http.retry.max_retries = 0;
    SubsonicProvider::new(SourceId::new("home").unwrap(), url, login, http).unwrap()
}

async fn read_request(stream: &mut tokio::net::TcpStream) -> Option<Seen> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.ok()?);
    }
    let head = String::from_utf8(head).unwrap();
    let mut first = head.split(' ');
    let (method, target) = (first.next()?.to_owned(), first.next()?.to_owned());
    let header = |name: &str| {
        let lines = head.lines().filter_map(|line| line.split_once(": "));
        let mut found = lines.filter(|(known, _)| known.eq_ignore_ascii_case(name));
        found.next().map(|(_, value)| value.to_owned())
    };
    let length = header("content-length").map_or(0, |length| length.parse().unwrap());
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.ok()?;
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let pairs = url::form_urlencoded::parse(query.as_bytes());
    let pairs = pairs.chain(url::form_urlencoded::parse(&body));
    let pairs: Vec<(String, String)> = pairs
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let range = header("range").and_then(|range| {
        let start = range.strip_prefix("bytes=")?.strip_suffix('-')?.to_owned();
        start.parse().ok()
    });
    Some(Seen {
        method,
        endpoint: path
            .strip_prefix("/music/rest/")?
            .strip_suffix(".view")?
            .to_owned(),
        values: pairs.iter().cloned().collect(),
        pairs,
        target,
        range,
    })
}

pub fn artists() -> Vec<Value> {
    [("ar1", "Mara Voss"), ("ar2", "Kōji"), ("ar3", "Ida Lund")]
        .map(|(id, name)| {
            json!({"id": id, "name": name, "coverArt": format!("ar-{id}"), "albumCount": 1,
            "musicBrainzId": "", "sortName": name.to_lowercase(), "userRating": 0})
        })
        .to_vec()
}

pub fn albums() -> Vec<Value> {
    let album = |id: &str, name: &str, artist: &str, by: &str| {
        json!({"id": id, "name": name, "artist": by, "artistId": artist, "coverArt": format!("al-{id}"),
            "songCount": 3, "duration": 540, "created": "2027-01-02T07:06:08.687Z", "year": 2019,
            "starred": "2027-01-02T08:00:00Z", "userRating": 4, "genres": [{"name": "Electronic"}],
            "musicBrainzId": "", "isCompilation": false, "sortName": name.to_lowercase(),
            "originalReleaseDate": {"year": 1999}, "releaseDate": {}, "releaseTypes": ["EP"],
            "recordLabels": [{"name": "Lamp"}], "artists": [{"id": artist, "name": by}],
            "displayArtist": by})
    };
    vec![
        album("al1", "Night Drive", "ar1", "Mara Voss"),
        album("al2", "B Sides", "ar2", "Kōji"),
    ]
}

pub fn songs() -> Vec<Value> {
    let song = |number: usize| {
        let (album, name, artist, by) = if number < 3 {
            ("al1", "Night Drive", "ar1", "Mara Voss")
        } else {
            ("al2", "B Sides", "ar2", "Kōji")
        };
        json!({"id": format!("so{number}"), "parent": album, "isDir": false, "title": format!("Song {number}"),
            "album": name, "artist": by, "track": number % 3 + 1, "discNumber": 1, "year": 2019,
            "genre": "Electronic", "coverArt": format!("al-{album}"), "size": file(number).len(),
            "contentType": "audio/flac", "suffix": "flac", "duration": 180, "bitRate": 900, "albumId": album,
            "artistId": artist, "type": "music", "bpm": 0, "sortName": format!("song {number}"),
            "created": "2027-01-02T07:06:08.69Z",
            "musicBrainzId": if number == 0 { "b1a9c0e9-d987-4042-ae91-78d6a3267d69" } else { "" },
            "genres": [{"name": "Electronic"}, {"name": "Night"}], "moods": ["calm"],
            "replayGain": {"trackGain": -3.2, "trackPeak": 0.91}, "channelCount": 2,
            "samplingRate": 96000, "bitDepth": 24, "artists": [{"id": artist, "name": by}],
            "displayArtist": by,
            "contributors": [{"role": "composer", "artist": {"id": "ar3", "name": "Ida Lund"}}]})
    };
    (0..6).map(song).collect()
}

/// The first song has a version with times, out of order and later than they should be, and one with a time missing.
fn lyrics(id: &str) -> Value {
    if id != "so0" {
        return json!({});
    }
    json!({"structuredLyrics": [
        {"lang": "xxx", "synced": true, "offset": 100, "line": [
            {"start": 2000, "value": "Second "}, {"start": 50, "value": "First"}, {"start": 3000, "value": ""}]},
        {"lang": "de", "synced": true, "line": [{"start": 0, "value": "Erste"}, {"value": "Zweite"}]},
        {"lang": "fr", "synced": false, "line": [{"value": " "}]},
    ]})
}

/// The stored file of a song.
pub fn file(number: usize) -> Vec<u8> {
    let bytes = (0..3000 + number).map(|at| (at * 7 + number) as u8);
    bytes.collect()
}

fn answer(kind: &Kind, seen: &Seen, marks: &mut Marks) -> Vec<u8> {
    let value = |name: &str| {
        seen.values
            .get(name)
            .map(String::as_str)
            .unwrap_or_default()
    };
    let count = |name: &str| value(name).parse::<usize>().unwrap_or(0);
    let public = seen.endpoint == "getOpenSubsonicExtensions" && !kind.private_extensions;
    if seen.method == "POST" && !kind.extensions.contains(&"formPost") {
        return message(kind, 10, json!({}));
    }
    if !(kind.open && public)
        && let Some(code) = refusal(kind, seen)
    {
        return message(kind, code, json!({}));
    }
    let id = value("id");
    let by_id = |all: Vec<Value>| all.into_iter().find(|item| item["id"] == id);
    if let "star" | "unstar" | "setRating" = seen.endpoint.as_str() {
        for (name, id) in &seen.pairs {
            if let "id" | "albumId" | "artistId" = name.as_str() {
                match seen.endpoint.as_str() {
                    "setRating" => {
                        let rating = value("rating").parse().unwrap();
                        marks.ratings.insert(id.clone(), rating);
                    }
                    endpoint => {
                        marks.stars.insert(id.clone(), endpoint == "star");
                    }
                }
            }
        }
        return message(kind, 0, json!({}));
    }
    if seen.endpoint.contains("Playlist") {
        return match marks.playlist(kind, seen) {
            Some(payload) => message(kind, 0, payload),
            None => message(kind, 70, json!({})),
        };
    }
    let (artists, albums, songs) = (
        || marks.on(artists()),
        || marks.on(albums()),
        || marks.on(songs()),
    );
    let album_songs = |album: &str| {
        let songs = songs().into_iter();
        songs
            .filter(|song| song["albumId"] == album)
            .collect::<Vec<_>>()
    };
    let page = |all: Vec<Value>, size: usize, offset: usize| {
        let cap = if kind.page_cap == 0 {
            size
        } else {
            size.min(kind.page_cap)
        };
        let offset = if kind.stuck { 0 } else { offset };
        all.into_iter().skip(offset).take(cap).collect::<Vec<_>>()
    };
    let payload = match seen.endpoint.as_str() {
        "ping" => Some(json!({})),
        "getScanStatus" if kind.open => {
            let mut status = json!({"scanning": false, "count": songs().len()});
            if let Some(last) = &kind.last_scan {
                let last = *last.lock().unwrap();
                status["scanning"] = (last == "now").into();
                status["lastScan"] = last.into();
            }
            Some(json!({"scanStatus": status}))
        }
        "getOpenSubsonicExtensions" if kind.open => {
            let all = kind.extensions.iter();
            let all: Vec<_> = all
                .map(|name| json!({"name": name, "versions": [1]}))
                .collect();
            Some(json!({"openSubsonicExtensions": all}))
        }
        // Like a server that has never heard of the endpoint.
        "getOpenSubsonicExtensions" => return http("404 Not Found", "text/html", &[], b"<html>"),
        "search3" if value("query").is_empty() && (!kind.open || kind.no_empty_search) => {
            Some(json!({"searchResult3": {}}))
        }
        "search3" if !value("query").is_empty() => {
            let named = |all: Vec<Value>, name: &str, count: usize| {
                let all = all.into_iter();
                let found =
                    all.filter(|item| item[name].as_str().unwrap().contains(value("query")));
                found.take(count).collect::<Vec<_>>()
            };
            Some(json!({"searchResult3": {
                "artist": named(artists(), "name", count("artistCount")),
                "album": named(albums(), "name", count("albumCount")),
                "song": named(songs(), "title", count("songCount")),
            }}))
        }
        "scrobble" if !id.is_empty() => Some(json!({})),
        "reportPlayback" if kind.extensions.contains(&"playbackReport") => Some(json!({})),
        "search3" => Some(json!({"searchResult3": {
            "artist": page(artists(), count("artistCount"), count("artistOffset")),
            "album": page(albums(), count("albumCount"), count("albumOffset")),
            "song": page(songs(), count("songCount"), count("songOffset")),
        }})),
        "getArtists" => Some(json!({"artists": {"ignoredArticles": "The", "index": [
            {"name": "A", "artist": artists()[..1]}, {"name": "K", "artist": artists()[1..]}]}})),
        "getAlbumList2" => {
            let list = page(albums(), count("size"), count("offset"));
            Some(json!({"albumList2": {"album": list}}))
        }
        "getArtist" => by_id(artists()).map(|artist| json!({"artist": artist})),
        "getAlbum" => by_id(albums()).map(|mut album| {
            album["song"] = album_songs(id).into();
            json!({"album": album})
        }),
        "getLyricsBySongId" if kind.extensions.contains(&"songLyrics") => {
            by_id(songs()).map(|_| json!({"lyricsList": lyrics(id)}))
        }
        "getSong" => by_id(songs()).map(|song| json!({"song": song})),
        "getCoverArt" if id.starts_with("ar-") || id.starts_with("al-") => {
            return http("200 OK", "image/webp", &[], b"an image");
        }
        "stream" if by_id(songs()).is_some() => return stream(kind, seen),
        _ => None,
    };
    match payload {
        Some(payload) => message(kind, 0, payload),
        None => message(kind, 70, json!({})),
    }
}

fn stream(kind: &Kind, seen: &Seen) -> Vec<u8> {
    let number = seen.values["id"][2..].parse().unwrap();
    let whole = file(number);
    let format = seen.values["format"].as_str();
    // Like Navidrome: what is good enough already comes as it is, and the offset is forgotten.
    if format != "raw" && format != "flac" {
        let offset = seen.values.get("timeOffset").map_or("0", String::as_str);
        let body = format!("{format} from {offset}");
        let head = "HTTP/1.1 200 OK\r\ncontent-type: audio/mpeg\r\naccept-ranges: none\r\ntransfer-encoding: chunked";
        return format!("{head}\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len()).into_bytes();
    }
    if kind.no_ranges {
        return http("200 OK", "audio/flac", &[], &whole);
    }
    let ranges = "accept-ranges: bytes".to_owned();
    let Some(start) = seen.range else {
        return http("200 OK", "audio/flac", &[ranges], &whole);
    };
    let part = format!(
        "content-range: bytes {start}-{}/{}",
        whole.len() - 1,
        whole.len()
    );
    let rest = &whole[usize::try_from(start).unwrap()..];
    http("206 Partial Content", "audio/flac", &[ranges, part], rest)
}

/// The error code for a wrong login.
fn refusal(kind: &Kind, seen: &Seen) -> Option<u32> {
    let value = |name: &str| seen.values.get(name).map(String::as_str);
    if let Some(key) = value("apiKey") {
        return if !kind.extensions.contains(&"apiKeyAuthentication") {
            Some(10)
        } else if value("u").is_some() {
            Some(43)
        } else {
            (key != API_KEY).then_some(44)
        };
    }
    let (Some(user), Some(token), Some(salt)) = (value("u"), value("t"), value("s")) else {
        return Some(10);
    };
    let expected = Md5::digest(format!("{PASSWORD}{salt}"));
    let expected: String = expected.iter().map(|byte| format!("{byte:02x}")).collect();
    (user != USER || token != expected || salt.len() < 6).then_some(40)
}

fn message(kind: &Kind, code: u32, payload: Value) -> Vec<u8> {
    let mut reply = payload;
    reply["version"] = "1.16.1".into();
    reply["status"] = if code == 0 { "ok" } else { "failed" }.into();
    if kind.open {
        reply["type"] = "navidrome".into();
        reply["serverVersion"] = "0.66.0".into();
        reply["openSubsonic"] = true.into();
    }
    if code != 0 {
        // Some servers name the user here.
        reply["error"] = json!({"code": code, "message": format!("no luck for {USER}")});
    }
    let body = json!({"subsonic-response": reply}).to_string();
    http("200 OK", "application/json", &[], body.as_bytes())
}

fn http(status: &str, kind: &str, headers: &[String], body: &[u8]) -> Vec<u8> {
    let mut head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n",
        body.len()
    );
    for header in headers {
        head += header;
        head += "\r\n";
    }
    head += "\r\n";
    [head.as_bytes(), body].concat()
}
