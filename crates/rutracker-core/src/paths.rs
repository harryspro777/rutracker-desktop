use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::error::{CoreError, Result};

/// Resolved XDG locations for the application.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub state_dir: PathBuf,
}

impl AppPaths {
    pub fn discover(app_id: &str) -> Self {
        let config_dir = xdg_dir("XDG_CONFIG_HOME", ".config").join(app_id);
        let data_dir = xdg_dir("XDG_DATA_HOME", ".local/share").join(app_id);
        let cache_dir = xdg_dir("XDG_CACHE_HOME", ".cache").join(app_id);
        let state_dir = xdg_dir("XDG_STATE_HOME", ".local/state").join(app_id);

        Self {
            config_dir,
            data_dir,
            cache_dir,
            state_dir,
        }
    }

    pub fn ensure(&self) -> Result<()> {
        for dir in [
            &self.config_dir,
            &self.data_dir,
            &self.cache_dir,
            &self.state_dir,
        ] {
            create_private_dir(dir)?;
        }
        Ok(())
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.json")
    }

    pub fn cookies_file(&self) -> PathBuf {
        self.data_dir.join("cookies.enc")
    }

    pub fn secrets_file(&self) -> PathBuf {
        self.data_dir.join("secrets.enc")
    }

    pub fn local_key_file(&self) -> PathBuf {
        self.data_dir.join(".local-key")
    }

    pub fn log_file(&self) -> PathBuf {
        self.state_dir.join("rutracker-desktop.log")
    }
}

/// `$HOME` with a conservative fallback for unusual environments.
pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn xdg_dir(variable: &str, fallback: &str) -> PathBuf {
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home_dir().join(fallback))
}

/// Expand a small, predictable subset of shell syntax: `~`, `$HOME`,
/// `${HOME}`, `$XDG_*`, and `${XDG_*}`.
pub fn expand_path(input: &str) -> PathBuf {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return PathBuf::new();
    }

    let mut value = trimmed.to_owned();
    if value == "~" {
        return home_dir();
    }
    if let Some(rest) = value.strip_prefix("~/") {
        value = home_dir().join(rest).to_string_lossy().into_owned();
    }

    for (var, fallback) in [
        ("XDG_CONFIG_HOME", ".config"),
        ("XDG_DATA_HOME", ".local/share"),
        ("XDG_CACHE_HOME", ".cache"),
        ("XDG_STATE_HOME", ".local/state"),
        ("XDG_DOWNLOAD_DIR", "Downloads"),
    ] {
        let replacement = env::var(var)
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(fallback))
            .to_string_lossy()
            .into_owned();
        value = value.replace(&format!("${{{var}}}"), &replacement);
        value = value.replace(&format!("${var}"), &replacement);
    }

    let home = home_dir().to_string_lossy().into_owned();
    value = value.replace("${HOME}", &home).replace("$HOME", &home);

    if value.starts_with("~/") {
        value = value.replacen("~/", &format!("{home}/"), 1);
    }

    PathBuf::from(value)
}

/// Best-effort XDG download directory detection.
pub fn default_download_dir() -> PathBuf {
    if let Ok(value) = env::var("XDG_DOWNLOAD_DIR") {
        if !value.trim().is_empty() {
            return expand_path(&value);
        }
    }

    let user_dirs = xdg_dir("XDG_CONFIG_HOME", ".config").join("user-dirs.dirs");
    if let Ok(text) = fs::read_to_string(&user_dirs) {
        for line in text.lines() {
            let line = line.trim();
            if let Some(value) = line.strip_prefix("XDG_DOWNLOAD_DIR=") {
                let value = value.trim_matches('"');
                if !value.is_empty() {
                    return expand_path(value);
                }
            }
        }
    }

    home_dir().join("Downloads")
}

pub fn create_private_dir(path: &Path) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    fs::create_dir_all(path).map_err(|e| CoreError::io(path, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Write a file atomically and restrict it to the current user on Unix.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        create_private_dir(parent)?;
    }

    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    {
        let mut file = fs::File::create(&tmp).map_err(|e| CoreError::io(&tmp, e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|e| CoreError::io(&tmp, e))?;
        }
        file.write_all(bytes).map_err(|e| CoreError::io(&tmp, e))?;
        file.sync_all().map_err(|e| CoreError::io(&tmp, e))?;
    }

    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        CoreError::io(path, e)
    })
}

pub fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_home() {
        let home = home_dir();
        assert_eq!(expand_path("~"), home);
        assert_eq!(expand_path("~/Downloads"), home.join("Downloads"));
    }

    #[test]
    fn expands_xdg_variables() {
        let expanded = expand_path("$XDG_CONFIG_HOME/noctalia");
        assert!(expanded.is_absolute());
        assert!(expanded.ends_with("noctalia"));
    }

    #[test]
    fn empty_path_stays_empty() {
        assert!(expand_path("   ").as_os_str().is_empty());
    }
}
