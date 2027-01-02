//! Settings, sources and state.

use rove_types::{Secret, config};

use crate::error::SecretProblem;

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CoreVersion {
    pub version: String,
    /// The newest database schema this build can open.
    pub schema: i64,
}

/// Read it, change a field and write it back. `version` stays as it was read.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AppConfig {
    pub version: u32,
    pub playback: PlaybackConfig,
    pub appearance: AppearanceConfig,
    pub history: HistoryConfig,
    pub online: OnlineConfig,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PlaybackConfig {
    /// 0 to 100.
    pub volume_percent: u8,
    /// Restore the queue, track and position at start, paused.
    pub restore_queue: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AppearanceConfig {
    pub theme: Theme,
    pub accent: Accent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Theme {
    System,
    Light,
    Dark,
}

/// The accent colours of `design/tokens.json`, in the same order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Accent {
    Ember,
    Amber,
    Moss,
    Tide,
    Iris,
    Rose,
    Ink,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct HistoryConfig {
    /// Record plays on this device. Nothing leaves it.
    pub record_plays: bool,
    /// Tell a server which of its tracks were played. Only plays that are recorded.
    pub report_plays: bool,
}

/// Which public services may be asked about the music. They get names of albums, artists and songs.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct OnlineConfig {
    /// Off until the user agrees. The switches below only count with this one.
    pub enabled: bool,
    /// MusicBrainz: first years, types, labels and genres of albums.
    pub album_info: bool,
    /// Cover Art Archive: missing covers.
    pub covers: bool,
    /// LRCLIB: missing lyrics, when they are opened.
    pub lyrics: bool,
}

// Both directions name every field, so a new setting does not compile until it is handled here.
impl From<config::AppConfig> for AppConfig {
    fn from(from: config::AppConfig) -> Self {
        let config::AppConfig {
            version,
            playback:
                config::PlaybackConfig {
                    volume_percent,
                    restore_queue,
                },
            appearance: config::AppearanceConfig { theme, accent },
            history:
                config::HistoryConfig {
                    record_plays,
                    report_plays,
                },
            online:
                config::OnlineConfig {
                    enabled,
                    album_info,
                    covers,
                    lyrics,
                },
        } = from;
        Self {
            version,
            playback: PlaybackConfig {
                volume_percent,
                restore_queue,
            },
            appearance: AppearanceConfig {
                theme: match theme {
                    config::Theme::System => Theme::System,
                    config::Theme::Light => Theme::Light,
                    config::Theme::Dark => Theme::Dark,
                },
                accent: match accent {
                    config::Accent::Ember => Accent::Ember,
                    config::Accent::Amber => Accent::Amber,
                    config::Accent::Moss => Accent::Moss,
                    config::Accent::Tide => Accent::Tide,
                    config::Accent::Iris => Accent::Iris,
                    config::Accent::Rose => Accent::Rose,
                    config::Accent::Ink => Accent::Ink,
                },
            },
            history: HistoryConfig {
                record_plays,
                report_plays,
            },
            online: OnlineConfig {
                enabled,
                album_info,
                covers,
                lyrics,
            },
        }
    }
}

impl From<AppConfig> for config::AppConfig {
    fn from(from: AppConfig) -> Self {
        Self {
            version: from.version,
            playback: config::PlaybackConfig {
                volume_percent: from.playback.volume_percent,
                restore_queue: from.playback.restore_queue,
            },
            appearance: config::AppearanceConfig {
                theme: match from.appearance.theme {
                    Theme::System => config::Theme::System,
                    Theme::Light => config::Theme::Light,
                    Theme::Dark => config::Theme::Dark,
                },
                accent: match from.appearance.accent {
                    Accent::Ember => config::Accent::Ember,
                    Accent::Amber => config::Accent::Amber,
                    Accent::Moss => config::Accent::Moss,
                    Accent::Tide => config::Accent::Tide,
                    Accent::Iris => config::Accent::Iris,
                    Accent::Rose => config::Accent::Rose,
                    Accent::Ink => config::Accent::Ink,
                },
            },
            history: config::HistoryConfig {
                record_plays: from.history.record_plays,
                report_plays: from.history.report_plays,
            },
            online: config::OnlineConfig {
                enabled: from.online.enabled,
                album_info: from.online.album_info,
                covers: from.online.covers,
                lyrics: from.online.lyrics,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SecretPersistence {
    /// Logins survive a restart.
    Persistent,
    /// Logins are gone when the app closes. Tell the user.
    SessionOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SecretState {
    pub persistence: SecretPersistence,
    /// Set when there was no platform store and the core keeps logins in memory instead.
    pub fallback: Option<SecretProblem>,
}

impl From<rove_app::SecretState> for SecretState {
    fn from(state: rove_app::SecretState) -> Self {
        Self {
            persistence: match state.persistence {
                rove_platform::Persistence::Persistent => SecretPersistence::Persistent,
                rove_platform::Persistence::SessionOnly => SecretPersistence::SessionOnly,
            },
            fallback: state.fallback.map(SecretProblem::from),
        }
    }
}

/// There is no `Debug`, because `credential` is a secret.
#[derive(uniffi::Record)]
pub struct NewSource {
    /// Provider type, for example `opensubsonic` or `local`.
    pub kind: String,
    pub name: String,
    /// Provider settings as a JSON object. Must not hold a secret.
    pub config_json: String,
    /// Goes to the secret store and never comes back.
    pub credential: Option<String>,
}

impl From<NewSource> for rove_app::NewSource {
    fn from(new: NewSource) -> Self {
        Self {
            kind: new.kind,
            name: new.name,
            config_json: new.config_json,
            credential: new.credential.map(Secret::new),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SourceInfo {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub config_json: String,
    pub has_credential: bool,
    pub enabled: bool,
}

impl From<rove_app::SourceInfo> for SourceInfo {
    fn from(source: rove_app::SourceInfo) -> Self {
        Self {
            id: source.id.into(),
            kind: source.kind,
            name: source.name,
            config_json: source.config_json,
            has_credential: source.has_credential,
            enabled: source.enabled,
        }
    }
}

/// What became of a login that is no longer needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CredentialCleanup {
    /// There was none. Not called `None`, which Swift confuses with an empty optional.
    NotNeeded,
    Deleted,
    /// The secret store could not delete it. The core tries again at each start.
    Pending,
}

impl From<rove_app::CredentialCleanup> for CredentialCleanup {
    fn from(cleanup: rove_app::CredentialCleanup) -> Self {
        match cleanup {
            rove_app::CredentialCleanup::None => Self::NotNeeded,
            rove_app::CredentialCleanup::Deleted => Self::Deleted,
            rove_app::CredentialCleanup::Pending => Self::Pending,
        }
    }
}

/// What a server said it supports.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SourceCheck {
    /// Product and version as the server names itself.
    pub server: Option<String>,
    pub extensions: Vec<ServerCapability>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ServerCapability {
    pub name: String,
    pub versions: Vec<u32>,
}

impl From<rove_app::Capabilities> for SourceCheck {
    fn from(found: rove_app::Capabilities) -> Self {
        let extension = |found: rove_types::Capability| ServerCapability {
            name: found.name.as_ref().to_owned(),
            versions: found.versions,
        };
        Self {
            server: found.server,
            extensions: found.extensions.into_iter().map(extension).collect(),
        }
    }
}
