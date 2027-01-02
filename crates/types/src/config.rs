//! Application settings that are stored as one JSON document.
//!
//! No secret belongs here. Missing fields take their defaults and unknown fields are ignored, so
//! adding a field needs no new version. Only a change of meaning raises [`AppConfig::VERSION`].

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("settings are not valid JSON of the expected shape (line {line}, column {column})")]
    Malformed { line: usize, column: usize },
    #[error("settings have version {found}, but this version of Rove knows only {supported}")]
    Newer { found: u32, supported: u32 },
    #[error("setting {field} is out of range")]
    OutOfRange { field: &'static str },
}

impl From<serde_json::Error> for ConfigError {
    // The message of serde_json quotes the input, so only the place is kept.
    fn from(error: serde_json::Error) -> Self {
        Self::Malformed {
            line: error.line(),
            column: error.column(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub version: u32,
    pub playback: PlaybackConfig,
    pub appearance: AppearanceConfig,
    pub history: HistoryConfig,
    pub online: OnlineConfig,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackConfig {
    /// 0 to 100.
    pub volume_percent: u8,
    /// Restore the queue, track and position at start, paused.
    pub restore_queue: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme: Theme,
    pub accent: Accent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// The accent colours of `design/tokens.json`, in the same order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    #[default]
    Ember,
    Amber,
    Moss,
    Tide,
    Iris,
    Rose,
    Ink,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryConfig {
    /// Record plays on this device. Nothing leaves it.
    pub record_plays: bool,
    /// Tell a server which of its tracks were played, so that it can count them. Only plays that are recorded.
    pub report_plays: bool,
}

/// Which public services may be asked about the music. They get names of albums, artists and songs, nothing about the
/// user. What was found stays when a service is turned off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OnlineConfig {
    /// Nothing is sent before the user agrees to it. The switches below only count with this one.
    pub enabled: bool,
    /// First years, types, labels and genres of albums, from MusicBrainz.
    pub album_info: bool,
    /// Missing covers, from the Cover Art Archive.
    pub covers: bool,
    /// Missing lyrics, from LRCLIB, when they are opened.
    pub lyrics: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            playback: PlaybackConfig::default(),
            appearance: AppearanceConfig::default(),
            history: HistoryConfig::default(),
            online: OnlineConfig::default(),
        }
    }
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            volume_percent: 100,
            restore_queue: true,
        }
    }
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            record_plays: true,
            report_plays: true,
        }
    }
}

impl Default for OnlineConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            album_info: true,
            covers: true,
            lyrics: true,
        }
    }
}

impl AppConfig {
    /// The version this build writes.
    pub const VERSION: u32 = 1;

    /// Reads and validates stored settings. A document without a version counts as version 1.
    ///
    /// A newer document is refused before its fields are read, so that it is not overwritten with
    /// a half-understood copy.
    pub fn from_json(json: &str) -> Result<Self, ConfigError> {
        // Read as a map first: serde would also accept an array for a struct.
        let fields: serde_json::Map<String, serde_json::Value> = serde_json::from_str(json)?;
        let found: u32 = match fields.get("version") {
            Some(value) => serde_json::from_value(value.clone())?,
            None => 1,
        };
        if found > Self::VERSION {
            return Err(ConfigError::Newer {
                found,
                supported: Self::VERSION,
            });
        }
        let config: Self = serde_json::from_str(json)?;
        config.validate()?;
        Ok(config)
    }

    pub fn to_json(&self) -> Result<String, ConfigError> {
        self.validate()?;
        Ok(serde_json::to_string(self)?)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.version != Self::VERSION {
            return Err(ConfigError::OutOfRange { field: "version" });
        }
        if self.playback.volume_percent > 100 {
            return Err(ConfigError::OutOfRange {
                field: "playback.volume_percent",
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip() {
        let config = AppConfig::default();
        config.validate().unwrap();
        assert_eq!(
            AppConfig::from_json(&config.to_json().unwrap()).unwrap(),
            config
        );
        assert_eq!(AppConfig::from_json("{}").unwrap(), config);
        assert_eq!(
            AppConfig::VERSION,
            1,
            "give documents without a version a migration first"
        );
    }

    #[test]
    fn unknown_fields_are_ignored_and_missing_ones_defaulted() {
        let json = r#"{"version":1,"later":{"a":[1]},"playback":{"volume_percent":30,"x":null}}"#;
        let config = AppConfig::from_json(json).unwrap();
        assert_eq!(config.playback.volume_percent, 30);
        assert!(config.playback.restore_queue);
        assert_eq!(config.appearance.theme, Theme::System);
    }

    #[test]
    fn settings_from_before_the_accent_still_load() {
        let old = r#"{"version":1,"appearance":{"theme":"dark"}}"#;
        let mut config = AppConfig::from_json(old).unwrap();
        assert_eq!(config.appearance.theme, Theme::Dark);
        assert_eq!(config.appearance.accent, Accent::Ember);

        config.appearance.accent = Accent::Tide;
        let json = config.to_json().unwrap();
        assert!(json.contains(r#""accent":"tide""#), "{json}");
        assert_eq!(AppConfig::from_json(&json).unwrap(), config);
    }

    #[test]
    fn bad_documents_are_refused() {
        assert_eq!(
            AppConfig::from_json(r#"{"version":2,"playback":"new shape"}"#),
            Err(ConfigError::Newer {
                found: 2,
                supported: 1
            })
        );
        assert_eq!(
            AppConfig::from_json(r#"{"version":0}"#),
            Err(ConfigError::OutOfRange { field: "version" })
        );
        assert_eq!(
            AppConfig::from_json(r#"{"playback":{"volume_percent":101}}"#),
            Err(ConfigError::OutOfRange {
                field: "playback.volume_percent"
            })
        );
        for json in ["", "[", "[]", r#"{"appearance":{"theme":"neon"}}"#] {
            assert!(matches!(
                AppConfig::from_json(json),
                Err(ConfigError::Malformed { .. })
            ));
        }
    }
}
