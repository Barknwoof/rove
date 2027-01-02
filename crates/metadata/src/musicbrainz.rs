//! Albums in MusicBrainz: first year, type, label, genres.

use rove_net::{HttpClient, NetError, Request};
use serde::Deserialize;

use crate::names::without_edition;
use crate::resolve::{Candidate, Verdict, Wanted, choose, has_names};
use crate::{decode, is_mbid, unless_missing};

const SEARCH_LIMIT: &str = "25";
const MAX_GENRES: usize = 10;

/// What MusicBrainz knows about an album.
#[derive(Clone, Debug, PartialEq)]
pub struct AlbumInfo {
    /// The id of the album as a whole, whatever the edition.
    pub release_group: String,
    /// The year in which it first came out.
    pub original_year: Option<i32>,
    /// For example `album`, `ep` or `single`.
    pub release_type: Option<String>,
    /// Only if the edition is certain, because another edition can have another label.
    pub label: Option<String>,
    /// Those with most votes first.
    pub genres: Vec<Genre>,
    pub artists: Vec<ArtistInfo>,
    /// From 0 to 1. 1 if the album carried a MusicBrainz id.
    pub confidence: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Genre {
    pub name: String,
    pub votes: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistInfo {
    pub mbid: String,
    pub name: String,
    pub genres: Vec<Genre>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Found(Box<AlbumInfo>),
    /// There are albums like it, but it is not clear that one of them is this one.
    Unsure,
    Nothing,
}

#[derive(Debug)]
pub struct MusicBrainz {
    base: String,
    http: HttpClient,
}

impl MusicBrainz {
    pub(crate) fn new(base: &str, http: HttpClient) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
            http,
        }
    }

    /// Looks an album up by the id that its files or its server gave, or else by its names. That takes one request or
    /// two.
    pub async fn album(&self, release: Option<&str>, wanted: &Wanted) -> Result<Outcome, NetError> {
        if let Some(release) = release.filter(|release| is_mbid(release))
            && let Some(info) = self.release(release, 1.0, true).await?
        {
            return Ok(Outcome::Found(Box::new(info)));
        }
        if !has_names(wanted) {
            return Ok(Outcome::Nothing);
        }
        match choose(wanted, &self.search(wanted).await?) {
            Verdict::Match {
                release,
                confidence,
            } => Ok(match self.release(&release, confidence, false).await? {
                Some(info) => Outcome::Found(Box::new(info)),
                None => Outcome::Nothing,
            }),
            Verdict::Unsure => Ok(Outcome::Unsure),
            Verdict::Nothing => Ok(Outcome::Nothing),
        }
    }

    async fn search(&self, wanted: &Wanted) -> Result<Vec<Candidate>, NetError> {
        let query = format!(
            "release:\"{}\" AND artist:\"{}\"",
            quoted(without_edition(&wanted.title)),
            quoted(&wanted.artist)
        );
        let request = Request::get(&format!("{}/release", self.base))?
            .query("query", query)
            .query("limit", SEARCH_LIMIT)
            .query("fmt", "json");
        let found: Found = decode(&self.http.send(request).await?)?;
        Ok(found
            .releases
            .into_iter()
            .filter_map(Release::candidate)
            .collect())
    }

    async fn release(
        &self,
        id: &str,
        confidence: f64,
        exact: bool,
    ) -> Result<Option<AlbumInfo>, NetError> {
        let request = Request::get(&format!("{}/release/{id}", self.base))?
            // A space becomes the plus sign of their documentation.
            .query("inc", "release-groups artist-credits labels genres")
            .query("fmt", "json");
        let Some(answer) = unless_missing(self.http.send(request).await)? else {
            return Ok(None);
        };
        let release: Release = decode(&answer)?;
        Ok(release.info(confidence, exact))
    }
}

/// As text between quotation marks of a search.
fn quoted(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

#[derive(Deserialize)]
struct Found {
    #[serde(default)]
    releases: Vec<Release>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Release {
    id: String,
    #[serde(default)]
    title: String,
    date: Option<String>,
    track_count: Option<u32>,
    #[serde(default)]
    artist_credit: Vec<Credit>,
    release_group: Option<Group>,
    #[serde(default)]
    label_info: Vec<LabelInfo>,
    #[serde(default)]
    genres: Vec<WireGenre>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Group {
    id: String,
    primary_type: Option<String>,
    first_release_date: Option<String>,
    #[serde(default)]
    genres: Vec<WireGenre>,
}

#[derive(Deserialize)]
struct Credit {
    #[serde(default)]
    name: String,
    joinphrase: Option<String>,
    artist: Option<WireArtist>,
}

#[derive(Deserialize)]
struct WireArtist {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    genres: Vec<WireGenre>,
}

#[derive(Deserialize)]
struct LabelInfo {
    label: Option<Label>,
}

#[derive(Deserialize)]
struct Label {
    name: Option<String>,
}

#[derive(Deserialize)]
struct WireGenre {
    name: String,
    #[serde(default)]
    count: i64,
}

impl Release {
    fn candidate(self) -> Option<Candidate> {
        let group = self.release_group?.id;
        if !is_mbid(&self.id) || !is_mbid(&group) {
            return None;
        }
        let artist = (self.artist_credit.iter())
            .flat_map(|credit| [&*credit.name, credit.joinphrase.as_deref().unwrap_or("")])
            .collect();
        Some(Candidate {
            release: self.id,
            group,
            title: self.title,
            artist,
            tracks: self.track_count,
            year: year(self.date.as_deref()),
        })
    }

    fn info(self, confidence: f64, exact: bool) -> Option<AlbumInfo> {
        let group = self.release_group.filter(|group| is_mbid(&group.id))?;
        let mut genres = ranked(group.genres);
        if genres.is_empty() {
            genres = ranked(self.genres);
        }
        let label = self
            .label_info
            .into_iter()
            .find_map(|info| info.label?.name);
        Some(AlbumInfo {
            release_group: group.id,
            original_year: year(group.first_release_date.as_deref()),
            release_type: group.primary_type.map(|kind| kind.to_lowercase()),
            label: label.filter(|label| exact && label != "[no label]"),
            genres,
            artists: (self.artist_credit.into_iter())
                .filter_map(|credit| credit.artist)
                .filter(|artist| is_mbid(&artist.id))
                .map(|artist| ArtistInfo {
                    mbid: artist.id,
                    name: artist.name,
                    genres: ranked(artist.genres),
                })
                .collect(),
            confidence,
        })
    }
}

fn ranked(genres: Vec<WireGenre>) -> Vec<Genre> {
    let mut genres: Vec<Genre> = genres
        .into_iter()
        .filter_map(|genre| {
            // Votes against a genre count below zero.
            let votes = u32::try_from(genre.count).ok().filter(|votes| *votes > 0)?;
            let name = genre.name.trim().to_owned();
            (!name.is_empty()).then_some(Genre { name, votes })
        })
        .collect();
    genres.sort_by(|a, b| b.votes.cmp(&a.votes).then_with(|| a.name.cmp(&b.name)));
    genres.truncate(MAX_GENRES);
    genres
}

/// The year of `1997-05-21`, `1997-05` or `1997`.
fn year(date: Option<&str>) -> Option<i32> {
    let year = date?.split('-').next()?.parse().ok()?;
    (1000..=9999).contains(&year).then_some(year)
}
