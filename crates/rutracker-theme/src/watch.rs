use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tracing::{debug, warn};

use crate::sources::ThemePaths;

/// A path that should be watched. Directories can be watched recursively or
/// only for direct children; the latter keeps the Noctalia thumbnail cache from
/// flooding the watcher with events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchTarget {
    pub path: PathBuf,
    pub recursive: bool,
}

impl WatchTarget {
    pub fn dir(path: impl Into<PathBuf>, recursive: bool) -> Self {
        Self {
            path: path.into(),
            recursive,
        }
    }

    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            recursive: false,
        }
    }
}

/// Build the set of theme-related paths. Missing files are represented by
/// their parent directory so creating them later still triggers a reload.
pub fn watch_targets(paths: &ThemePaths) -> Vec<WatchTarget> {
    let mut targets = Vec::new();

    add_dir(&mut targets, &paths.noctalia_config, true);
    add_dir(
        &mut targets,
        &paths.noctalia_state.join("community-palettes"),
        true,
    );
    add_dir(&mut targets, &paths.noctalia_cache, false);
    add_dir(&mut targets, &paths.matugen_config, true);
    add_dir(&mut targets, &paths.matugen_cache, true);
    add_dir(&mut targets, &paths.gtk4_dir, false);
    add_dir(&mut targets, &paths.gtk3_dir, false);

    add_file(&mut targets, &paths.gtk4_css);
    add_file(&mut targets, &paths.gtk4_dir.join("colors.css"));
    add_file(&mut targets, &paths.gtk3_css);
    add_file(&mut targets, &paths.gtk_settings_file());
    add_file(&mut targets, &paths.pywal_colors);
    add_file(&mut targets, &paths.noctalia_config_file());
    add_file(&mut targets, &paths.noctalia_lua);

    // Preserve recursive watches when a file and its directory are both in the
    // list, and drop duplicates.
    let mut unique: BTreeMap<PathBuf, bool> = BTreeMap::new();
    for target in targets {
        unique
            .entry(target.path)
            .and_modify(|recursive| *recursive |= target.recursive)
            .or_insert(target.recursive);
    }
    unique
        .into_iter()
        .map(|(path, recursive)| WatchTarget { path, recursive })
        .collect()
}

fn add_dir(targets: &mut Vec<WatchTarget>, path: &Path, recursive: bool) {
    if path.is_dir() {
        targets.push(WatchTarget::dir(path, recursive));
    }
}

fn add_file(targets: &mut Vec<WatchTarget>, path: &Path) {
    if path.exists() {
        targets.push(WatchTarget::file(path));
        return;
    }
    if let Some(parent) = path.parent() {
        if parent.is_dir() {
            targets.push(WatchTarget::dir(parent, false));
        }
    }
}

/// Watches theme files and calls `callback` after a short debounce. The worker
/// lives on its own thread, which keeps `notify`'s synchronous callback out of
/// the async runtime.
pub struct ThemeWatcher {
    watcher: Option<RecommendedWatcher>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for ThemeWatcher {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ThemeWatcher")
            .finish_non_exhaustive()
    }
}

impl ThemeWatcher {
    pub fn start<F>(targets: Vec<WatchTarget>, callback: F) -> notify::Result<Self>
    where
        F: Fn() + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
                Ok(event) => {
                    if matches!(event.kind, EventKind::Access(_)) {
                        return;
                    }
                    let _ = sender.send(());
                }
                Err(error) => {
                    warn!(%error, "theme watcher error");
                }
            })?;

        for target in targets {
            if !target.path.exists() {
                continue;
            }
            let mode = if target.recursive {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            };
            if let Err(error) = watcher.watch(&target.path, mode) {
                warn!(path = %target.path.display(), %error, "could not watch theme path");
            } else {
                debug!(path = %target.path.display(), recursive = target.recursive, "watching theme path");
            }
        }

        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("rutracker-theme-watch".into())
            .spawn(move || {
                while !worker_stop.load(Ordering::Relaxed) {
                    match receiver.recv_timeout(Duration::from_millis(500)) {
                        Ok(()) => {
                            // Coalesce editors that write a file in several
                            // steps, and Noctalia rewriting several templates.
                            while receiver.recv_timeout(Duration::from_millis(350)).is_ok() {}
                            if !worker_stop.load(Ordering::Relaxed) {
                                callback();
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            })?;

        Ok(Self {
            watcher: Some(watcher),
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for ThemeWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Dropping the watcher closes the event sender, which wakes the worker
        // even if it is currently waiting for a debounce window.
        self.watcher.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::ThemePaths;
    use std::fs;
    use std::sync::mpsc;

    fn paths(root: &Path) -> ThemePaths {
        ThemePaths {
            home: root.to_path_buf(),
            config_home: root.join("config"),
            state_home: root.join("state"),
            cache_home: root.join("cache"),
            noctalia_config: root.join("config/noctalia"),
            noctalia_state: root.join("state/noctalia"),
            noctalia_cache: root.join("cache/noctalia"),
            noctalia_lua: root.join("config/hypr/noctalia.lua"),
            matugen_config: root.join("config/matugen"),
            matugen_cache: root.join("cache/matugen"),
            pywal_colors: root.join("cache/wal/colors.json"),
            gtk4_dir: root.join("config/gtk-4.0"),
            gtk3_dir: root.join("config/gtk-3.0"),
            gtk4_css: root.join("config/gtk-4.0/gtk.css"),
            gtk3_css: root.join("config/gtk-3.0/gtk.css"),
        }
    }

    #[test]
    fn targets_include_existing_directories() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        fs::create_dir_all(&paths.noctalia_config).unwrap();
        fs::create_dir_all(&paths.gtk4_dir).unwrap();
        let targets = watch_targets(&paths);
        assert!(targets
            .iter()
            .any(|target| target.path == paths.noctalia_config && target.recursive));
        assert!(targets.iter().any(|target| target.path == paths.gtk4_dir));
        // A missing file contributes its parent, not the missing path itself.
        assert!(!targets
            .iter()
            .any(|target| target.path == paths.pywal_colors));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn watcher_fires_on_file_change() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        fs::create_dir_all(&paths.noctalia_config).unwrap();
        let config = paths.noctalia_config.join("config.toml");
        fs::write(&config, "[theme]\nmode = \"dark\"\n").unwrap();

        let (sender, receiver) = mpsc::channel();
        let _watcher = ThemeWatcher::start(watch_targets(&paths), move || {
            let _ = sender.send(());
        })
        .unwrap();

        // Give inotify a moment to register the watch before writing.
        std::thread::sleep(Duration::from_millis(150));
        fs::write(&config, "[theme]\nmode = \"light\"\n").unwrap();
        let received = receiver.recv_timeout(Duration::from_secs(4));
        assert!(received.is_ok(), "theme watcher did not report a change");
    }
}
