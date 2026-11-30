//! Shared building blocks for the RuTracker desktop client.
//!
//! This crate intentionally contains no HTTP or UI code: it owns application
//! paths, persisted configuration, and the secret store used by the Tauri shell
//! and the RuTracker client.

pub mod config;
pub mod error;
pub mod paths;
pub mod secrets;

pub use config::{
    load_config, load_config_lenient, save_config, AppConfig, ProxyConfig, ProxyKind, ThemeMode,
    ThemeSettings, ThemeSource, TorrentClientConfig, TorrentClientKind,
};
pub use error::{CoreError, Result};
pub use paths::AppPaths;
pub use secrets::{
    LocalCipher, SecretStore, PROXY_PASSWORD, QBITTORRENT_PASSWORD, RUTRACKER_PASSWORD,
    RUTRACKER_USERNAME, TRANSMISSION_PASSWORD,
};

/// Application identifier used for XDG directories and keyring entries.
pub const APP_ID: &str = "rutracker-desktop";
pub const APP_NAME: &str = "RuTracker Desktop";
pub const KEYRING_SERVICE: &str = "rutracker-desktop";
