//! Tauri shell for RuTracker Desktop.
//!
//! The shell owns the application state, exposes a small command surface to the
//! static Material Design frontend, and keeps the theme watcher and cookie jar
//! alive for the lifetime of the process.

mod commands;
mod error;
mod external_browser;
mod state;

use rutracker_core::{load_config_lenient, AppPaths, APP_ID};
use rutracker_theme::{ThemeLoader, ThemePaths};
use tauri::Manager;
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

use crate::state::AppState;

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(
            "info,rutracker_desktop_lib=debug,rutracker_client=debug,rutracker_theme=debug",
        )
    });
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .try_init();
}

/// Development-only automation hooks used by smoke tests. They are compiled
/// out of release builds so no environment variable can open a browser or
/// perform requests behind the user's back.
#[cfg(debug_assertions)]
fn spawn_dev_hooks(app_handle: &tauri::AppHandle) {
    if std::env::var_os("RUTRACKER_AUTO_LOGIN").is_some() {
        let handle = app_handle.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            let state = handle.state::<AppState>();
            match commands::browser_login(handle.clone(), state).await {
                Ok(payload) => info!(status = %payload.status, "auto external login finished"),
                Err(error) => warn!(%error, "auto external login failed"),
            }
        });
    }
    if std::env::var_os("RUTRACKER_IMPORT_SESSION").is_some() {
        let handle = app_handle.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            let state = handle.state::<AppState>();
            match commands::import_firefox_session(handle.clone(), state).await {
                Ok(payload) => info!(status = %payload.status, "auto session import finished"),
                Err(error) => warn!(%error, "auto session import failed"),
            }
        });
    }
    if let Some(query) = std::env::var_os("RUTRACKER_SMOKE_SEARCH") {
        let handle = app_handle.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            let state = handle.state::<AppState>();
            let search = rutracker_client::models::SearchQuery {
                query: query.to_string_lossy().into_owned(),
                ..Default::default()
            };
            match commands::search(state, search).await {
                Ok(page) => info!(
                    count = page.items.len(),
                    total = ?page.total_results,
                    ids = ?page.items.iter().take(5).map(|item| item.id).collect::<Vec<_>>(),
                    "smoke search finished"
                ),
                Err(error) => warn!(%error, "smoke search failed"),
            }
        });
    }
    if let Some(id) = std::env::var_os("RUTRACKER_SMOKE_DOWNLOAD") {
        let handle = app_handle.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
            let state = handle.state::<AppState>();
            let id = id.to_string_lossy().parse::<u64>().unwrap_or_default();
            match commands::download_torrent(state, id, Some("Smoke test".into())).await {
                Ok(result) => info!(
                    path = %result.path,
                    bytes = result.bytes,
                    "smoke torrent download finished"
                ),
                Err(error) => warn!(%error, "smoke torrent download failed"),
            }
        });
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_logging();

    let paths = AppPaths::discover(APP_ID);
    if let Err(error) = paths.ensure() {
        error!(%error, "could not create application directories");
        eprintln!("Не удалось создать каталоги приложения: {error}");
        std::process::exit(1);
    }

    let (config, notice) = load_config_lenient(&paths.config_file());
    let theme_paths = ThemePaths::discover();
    let theme = ThemeLoader::with_paths(config.theme.clone(), theme_paths).load();
    info!(
        source = %theme.source,
        mode = %theme.mode,
        "theme resolved"
    );

    let state = match AppState::new(paths, config, theme) {
        Ok(state) => state,
        Err(error) => {
            error!(%error, "could not initialise application state");
            eprintln!("Не удалось запустить RuTracker Desktop: {error}");
            std::process::exit(1);
        }
    };
    state.set_notice(notice);

    let builder = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::login,
            commands::browser_login,
            commands::cancel_browser_login,
            commands::import_firefox_session,
            commands::logout,
            commands::check_session,
            commands::search,
            commands::get_topic,
            commands::get_torrent_files,
            commands::download_torrent,
            commands::send_torrent,
            commands::open_magnet,
            commands::open_url,
            commands::open_path,
            commands::get_categories,
            commands::save_settings,
            commands::test_torrent_client,
            commands::refresh_theme,
            commands::open_download_dir,
        ])
        .setup(|app| {
            let state = app.state::<AppState>();
            state.start_theme_watcher(app.handle().clone());
            Ok(())
        });

    let app = match builder.build(tauri::generate_context!()) {
        Ok(app) => app,
        Err(error) => {
            error!(%error, "could not build the Tauri application");
            eprintln!("Не удалось создать окно приложения: {error}");
            std::process::exit(1);
        }
    };

    app.run(|app_handle, event| match event {
        tauri::RunEvent::Ready => {
            #[cfg(debug_assertions)]
            spawn_dev_hooks(app_handle);
        }
        tauri::RunEvent::Exit => {
            let state = app_handle.state::<AppState>();
            state.stop_theme_watcher();
            if let Err(error) = state.save_cookies() {
                warn!(%error, "could not persist the cookie jar on exit");
            }
        }
        _ => {}
    });
}
