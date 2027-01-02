//! Covers from the Cover Art Archive, by MusicBrainz id.

use rove_net::{HttpClient, NetError, Request};
use rove_types::{ErrorKind, Redacted};

use crate::{is_mbid, unless_missing};

const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// A cover in the archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cover {
    /// Of one edition.
    Release(String),
    /// Of the album as a whole.
    ReleaseGroup(String),
}

impl Cover {
    /// Short text that [`Self::parse`] reads again.
    pub fn id(&self) -> String {
        self.path()
    }

    pub fn parse(id: &str) -> Option<Self> {
        let (kind, mbid) = id.split_once('/')?;
        if !is_mbid(mbid) {
            return None;
        }
        match kind {
            "release" => Some(Self::Release(mbid.to_owned())),
            "release-group" => Some(Self::ReleaseGroup(mbid.to_owned())),
            _ => None,
        }
    }

    fn path(&self) -> String {
        match self {
            Self::Release(mbid) => format!("release/{mbid}"),
            Self::ReleaseGroup(mbid) => format!("release-group/{mbid}"),
        }
    }
}

/// The sizes that the archive keeps, as the longest side in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverSize {
    Small = 250,
    Medium = 500,
    Large = 1200,
}

impl CoverSize {
    /// The smallest that is not smaller than `px`, if there is one.
    pub fn for_px(px: u32) -> Self {
        match px {
            0..=250 => Self::Small,
            251..=500 => Self::Medium,
            _ => Self::Large,
        }
    }

    pub const fn px(self) -> u32 {
        self as u32
    }
}

#[derive(Debug)]
pub struct CoverArtArchive {
    base: String,
    http: HttpClient,
}

impl CoverArtArchive {
    pub(crate) fn new(base: &str, http: HttpClient) -> Self {
        Self {
            base: base.trim_end_matches('/').to_owned(),
            http,
        }
    }

    /// The encoded image. `None` if the archive has none.
    pub async fn front(&self, cover: &Cover, size: CoverSize) -> Result<Option<Vec<u8>>, NetError> {
        if Cover::parse(&cover.id()).is_none() {
            return Ok(None);
        }
        let url = format!("{}/{}/front-{}", self.base, cover.path(), size.px());
        // It answers with the address of the image at the Internet Archive.
        let request = Request::get(&url)?.max_bytes(MAX_BYTES);
        let Some(answer) = unless_missing(self.http.send(request).await)? else {
            return Ok(None);
        };
        if !is_image(answer.body()) {
            return Err(NetError {
                kind: ErrorKind::BadResponse,
                retry_after: None,
                status: Some(answer.status()),
                detail: Redacted::text("not an image"),
            });
        }
        Ok(Some(answer.into_body().to_vec()))
    }
}

/// By its first bytes: JPEG, PNG, GIF or WebP.
fn is_image(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\xff\xd8\xff")
        || bytes.starts_with(b"\x89PNG\r\n")
        || bytes.starts_with(b"GIF8")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}
