use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{CoreError, Result};
use crate::paths::{atomic_write, default_download_dir, expand_path, read_optional};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyKind {
    #[default]
    Http,
    /// TLS-прокси (CONNECT inside TLS), как в официальном плагине RuTracker.
    Https,
    Socks5,
    Socks5h,
}

impl ProxyKind {
    pub fn as_url_scheme(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks5 => "socks5",
            Self::Socks5h => "socks5h",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Http => "HTTP",
            Self::Https => "HTTPS (TLS-прокси)",
            Self::Socks5 => "SOCKS5",
            Self::Socks5h => "SOCKS5 (remote DNS)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProxyConfig {
    pub enabled: bool,
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub username: String,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: ProxyKind::Http,
            host: String::new(),
            port: 8080,
            username: String::new(),
        }
    }
}

impl ProxyConfig {
    pub fn validate(&self) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        if self.host.trim().is_empty() {
            return Err(CoreError::Config("не указан хост прокси".into()));
        }
        if self.port == 0 {
            return Err(CoreError::Config("не указан порт прокси".into()));
        }
        Ok(())
    }

    /// Build a proxy URL accepted by `reqwest`. Credentials are kept out of
    /// configuration files and are supplied by the secret store at runtime.
    pub fn to_url(&self, password: Option<&str>) -> Result<Option<String>> {
        if !self.enabled {
            return Ok(None);
        }
        self.validate()?;

        let host = self.host.trim();
        let host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        let raw = format!("{}://{}:{}", self.kind.as_url_scheme(), host, self.port);
        let mut url = Url::parse(&raw)
            .map_err(|e| CoreError::Config(format!("некорректный адрес прокси: {e}")))?;

        if !self.username.trim().is_empty() {
            url.set_username(self.username.trim())
                .map_err(|_| CoreError::Config("некорректное имя пользователя прокси".into()))?;
            if let Some(password) = password.filter(|p| !p.is_empty()) {
                url.set_password(Some(password))
                    .map_err(|_| CoreError::Config("некорректный пароль прокси".into()))?;
            }
        }

        Ok(Some(url.to_string()))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TorrentClientKind {
    #[default]
    None,
    Qbittorrent,
    Transmission,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TorrentClientConfig {
    pub kind: TorrentClientKind,
    pub url: String,
    pub username: String,
}

impl Default for TorrentClientConfig {
    fn default() -> Self {
        Self {
            kind: TorrentClientKind::None,
            url: "http://127.0.0.1:8080".into(),
            username: "admin".into(),
        }
    }
}

impl TorrentClientConfig {
    pub fn validate(&self) -> Result<()> {
        if self.kind == TorrentClientKind::None {
            return Ok(());
        }
        let url = Url::parse(self.url.trim())
            .map_err(|e| CoreError::Config(format!("некорректный адрес torrent-клиента: {e}")))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(CoreError::Config(
                "адрес torrent-клиента должен начинаться с http:// или https://".into(),
            ));
        }
        Ok(())
    }

    pub fn endpoint(&self, path: &str) -> Result<Url> {
        let base = self.url.trim().trim_end_matches('/');
        Url::parse(&format!("{base}{path}"))
            .map_err(|e| CoreError::Config(format!("некорректный адрес torrent-клиента: {e}")))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Auto,
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ThemeSource {
    /// Try the custom file, Noctalia, Matugen, GTK and pywal in that order.
    #[default]
    Auto,
    /// Only Noctalia palettes (config, palette files, noctalia.lua, cache).
    Noctalia,
    /// Matugen JSON palettes and GTK CSS generated by Matugen.
    Matugen,
    /// GTK 4 / GTK 3 colours.
    Gtk,
    /// pywal colours.
    Pywal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ThemeSettings {
    pub mode: ThemeMode,
    /// Preferred palette backend. `Auto` keeps the historical priority.
    pub source: ThemeSource,
    /// Optional user-supplied palette (Noctalia JSON, GTK CSS, pywal JSON, QML).
    pub custom_file: Option<String>,
}

impl Default for ThemeSettings {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Auto,
            source: ThemeSource::Auto,
            custom_file: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppConfig {
    pub base_url: String,
    pub proxy: ProxyConfig,
    pub download_dir: String,
    pub torrent_client: TorrentClientConfig,
    pub theme: ThemeSettings,
    pub only_seeded: bool,
    pub min_seeds: u32,
    pub remember_credentials: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            base_url: "https://rutracker.org".into(),
            proxy: ProxyConfig::default(),
            download_dir: default_download_dir().to_string_lossy().into_owned(),
            torrent_client: TorrentClientConfig::default(),
            theme: ThemeSettings::default(),
            only_seeded: true,
            min_seeds: 1,
            remember_credentials: true,
        }
    }
}

impl AppConfig {
    pub fn validate(&self) -> Result<()> {
        let base = Url::parse(self.base_url.trim())
            .map_err(|e| CoreError::Config(format!("некорректный адрес RuTracker: {e}")))?;
        if !matches!(base.scheme(), "http" | "https") {
            return Err(CoreError::Config(
                "адрес RuTracker должен начинаться с http:// или https://".into(),
            ));
        }
        if self.download_dir.trim().is_empty() {
            return Err(CoreError::Config("не указана папка загрузок".into()));
        }
        self.proxy.validate()?;
        self.torrent_client.validate()?;
        Ok(())
    }

    pub fn download_dir_path(&self) -> PathBuf {
        let path = expand_path(&self.download_dir);
        if path.as_os_str().is_empty() {
            default_download_dir()
        } else {
            path
        }
    }
}

pub fn load_config(path: &Path) -> Result<AppConfig> {
    let Some(bytes) = read_optional(path).map_err(|e| CoreError::io(path, e))? else {
        return Ok(AppConfig::default());
    };
    let config: AppConfig = serde_json::from_slice(&bytes)?;
    config.validate()?;
    Ok(config)
}

pub fn save_config(path: &Path, config: &AppConfig) -> Result<()> {
    config.validate()?;
    let bytes = serde_json::to_vec_pretty(config)?;
    atomic_write(path, &bytes)
}

/// Read a configuration, falling back to defaults when the file is damaged.
/// The damaged file is kept next to the original as `config.json.broken`.
pub fn load_config_lenient(path: &Path) -> (AppConfig, Option<String>) {
    match load_config(path) {
        Ok(config) => (config, None),
        Err(error) => {
            let backup = path.with_extension("json.broken");
            let _ = fs::rename(path, &backup);
            (
                AppConfig::default(),
                Some(format!(
                    "Не удалось прочитать настройки: {error}. Использованы значения по умолчанию."
                )),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        AppConfig::default().validate().unwrap();
    }

    #[test]
    fn config_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut config = AppConfig {
            proxy: ProxyConfig {
                enabled: true,
                kind: ProxyKind::Socks5h,
                host: "127.0.0.1".into(),
                port: 9050,
                username: String::new(),
            },
            min_seeds: 3,
            ..AppConfig::default()
        };
        config.theme.mode = ThemeMode::Light;
        config.theme.source = ThemeSource::Matugen;
        save_config(&path, &config).unwrap();
        let loaded = load_config(&path).unwrap();
        assert_eq!(loaded.proxy.kind, ProxyKind::Socks5h);
        assert_eq!(loaded.theme.mode, ThemeMode::Light);
        assert_eq!(loaded.theme.source, ThemeSource::Matugen);
        assert_eq!(loaded.min_seeds, 3);
    }

    #[test]
    fn theme_source_defaults_to_auto_for_old_configs() {
        let settings: ThemeSettings = serde_json::from_str(r#"{"mode":"dark"}"#).unwrap();
        assert_eq!(settings.source, ThemeSource::Auto);
        assert_eq!(settings.mode, ThemeMode::Dark);
    }

    #[test]
    fn proxy_url_contains_credentials() {
        let proxy = ProxyConfig {
            enabled: true,
            kind: ProxyKind::Http,
            host: "proxy.local".into(),
            port: 3128,
            username: "user".into(),
        };
        let url = proxy.to_url(Some("p@ss word")).unwrap().unwrap();
        assert!(url.starts_with("http://"));
        assert!(url.contains("proxy.local:3128"));
        assert!(url.contains("user"));
    }

    #[test]
    fn https_proxy_uses_tls_scheme() {
        let proxy = ProxyConfig {
            enabled: true,
            kind: ProxyKind::Https,
            host: "ps1.blockme.site".into(),
            port: 443,
            username: String::new(),
        };
        let url = proxy.to_url(None).unwrap().unwrap();
        assert_eq!(url, "https://ps1.blockme.site/");
    }

    #[test]
    fn disabled_proxy_has_no_url() {
        assert!(ProxyConfig::default().to_url(None).unwrap().is_none());
    }
}
