//! Identifiers that name a source and the items inside it.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Text that is not a valid id. The offending text is left out, because ids can hold private names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ParseIdError {
    #[error("a source id must be 1 to 64 letters, digits, '-' or '_'")]
    Source,
    #[error("unknown item kind")]
    Kind,
    #[error("an item key must look like kind:source:remote-id")]
    Shape,
}

/// Names one configured source.
///
/// It is random and made once, when the user adds the source. It is never derived from a URL, so
/// moving a server to a new address keeps the library.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SourceId(Arc<str>);

impl SourceId {
    pub const MAX_LEN: usize = 64;

    /// Accepts 1 to 64 ASCII letters, digits, `-` or `_`.
    ///
    /// The narrow alphabet is what lets [`ItemKey`] use a plain separator without escaping.
    pub fn new(text: impl AsRef<str>) -> Result<Self, ParseIdError> {
        let text = text.as_ref();
        let allowed = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        if text.is_empty() || text.len() > Self::MAX_LEN || !text.bytes().all(allowed) {
            return Err(ParseIdError::Source);
        }
        Ok(Self(text.into()))
    }

    /// Builds an id from 16 random bytes supplied by the caller, as 32 lower-case hex digits.
    pub fn from_random_bytes(bytes: [u8; 16]) -> Self {
        Self(format!("{:032x}", u128::from_be_bytes(bytes)).into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for SourceId {
    type Err = ParseIdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::new(text)
    }
}

impl TryFrom<String> for SourceId {
    type Error = ParseIdError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(text)
    }
}

impl From<SourceId> for String {
    fn from(id: SourceId) -> Self {
        id.0.as_ref().to_owned()
    }
}

/// What an [`ItemKey`] points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    Track,
    Album,
    Artist,
    Playlist,
    Genre,
}

impl ItemKind {
    /// Stable lower-case name, used in stored keys and in the database.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Artist => "artist",
            Self::Playlist => "playlist",
            Self::Genre => "genre",
        }
    }
}

impl fmt::Display for ItemKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ItemKind {
    type Err = ParseIdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "track" => Ok(Self::Track),
            "album" => Ok(Self::Album),
            "artist" => Ok(Self::Artist),
            "playlist" => Ok(Self::Playlist),
            "genre" => Ok(Self::Genre),
            _ => Err(ParseIdError::Kind),
        }
    }
}

/// One item in one source.
///
/// The text form is `kind:source:remote-id`. The remote id comes last and is taken verbatim, so any
/// string a server uses (colons, slashes, spaces, any script) survives a round trip unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ItemKey {
    pub source: SourceId,
    pub kind: ItemKind,
    pub remote_id: Arc<str>,
}

impl ItemKey {
    pub fn new(source: SourceId, kind: ItemKind, remote_id: impl Into<Arc<str>>) -> Self {
        Self {
            source,
            kind,
            remote_id: remote_id.into(),
        }
    }
}

impl fmt::Display for ItemKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.kind, self.source, self.remote_id)
    }
}

impl FromStr for ItemKey {
    type Err = ParseIdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (kind, rest) = text.split_once(':').ok_or(ParseIdError::Shape)?;
        let (source, remote_id) = rest.split_once(':').ok_or(ParseIdError::Shape)?;
        Ok(Self::new(source.parse()?, kind.parse()?, remote_id))
    }
}

impl TryFrom<String> for ItemKey {
    type Error = ParseIdError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<ItemKey> for String {
    fn from(key: ItemKey) -> Self {
        key.to_string()
    }
}

/// A source's own handle for an image. It is separate from [`ItemKey`] because servers number
/// cover art independently of the album or artist that shows it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ArtworkRef {
    pub source: SourceId,
    pub remote_id: Arc<str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> SourceId {
        SourceId::new("a1-B_2").unwrap()
    }

    #[test]
    fn any_remote_id_round_trips() {
        let kinds = [
            ItemKind::Track,
            ItemKind::Album,
            ItemKind::Artist,
            ItemKind::Playlist,
            ItemKind::Genre,
        ];
        let remote_ids = [
            "",
            "42",
            ":",
            "::a::",
            "track:x:y",
            "/music/A b/Ünï — 曲.flac",
            "C:\\Music\\a%20b.mp3",
            "line\nbreak\ttab\0nul",
            " leading and trailing ",
            "\"quoted\" 'text' 🎵",
        ];
        for kind in kinds {
            for remote in remote_ids {
                let key = ItemKey::new(source(), kind, remote);
                assert_eq!(key.to_string().parse::<ItemKey>().unwrap(), key);
                let json = serde_json::to_string(&key).unwrap();
                assert_eq!(serde_json::from_str::<ItemKey>(&json).unwrap(), key);
            }
        }
    }

    #[test]
    fn malformed_keys_are_refused() {
        assert_eq!("".parse::<ItemKey>(), Err(ParseIdError::Shape));
        assert_eq!("track:only".parse::<ItemKey>(), Err(ParseIdError::Shape));
        assert_eq!("song:s:1".parse::<ItemKey>(), Err(ParseIdError::Kind));
        assert_eq!("track::1".parse::<ItemKey>(), Err(ParseIdError::Source));
    }

    #[test]
    fn source_ids_are_checked() {
        for bad in [
            "",
            "a:b",
            "a b",
            "https://example.org",
            "é",
            &"x".repeat(65),
        ] {
            assert_eq!(SourceId::new(bad), Err(ParseIdError::Source));
        }
        assert!(SourceId::new("x".repeat(64)).is_ok());
        assert!(serde_json::from_str::<SourceId>("\"a:b\"").is_err());
    }

    #[test]
    fn random_ids_keep_leading_zeros() {
        let mut bytes = [0; 16];
        bytes[15] = 0xab;
        let id = SourceId::from_random_bytes(bytes);
        assert_eq!(id.as_str(), "000000000000000000000000000000ab");
        assert_eq!(SourceId::new(id.as_str()).unwrap(), id);
    }
}
