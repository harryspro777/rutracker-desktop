use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use rutracker_client::models::{
    Category, DownloadResult, LoginOutcome, SearchPage, SearchQuery, SessionStatus, TopicDetail,
    TorrentClientTest, TorrentListing,
};
use rutracker_client::{bencode, fallback_categories, torrent_client, ClientError};
use rutracker_core::{
    save_config, AppConfig, TorrentClientConfig, TorrentClientKind, PROXY_PASSWORD,
    QBITTORRENT_PASSWORD, RUTRACKER_PASSWORD, TRANSMISSION_PASSWORD,
};
use rutracker_theme::ThemeSnapshot;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tracing::{debug, warn};
use url::Url;

use crate::error::AppError;
use crate::external_browser::{self, LoginPayload};
use crate::state::AppState;

const FIREFOX_LOGIN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const FIREFOX_POLL: Duration = Duration::from_secs(1);
const FIREFOX_VERIFY_INTERVAL: Duration = Duration::from_secs(4);
const FIREFOX_VERIFY_ATTEMPTS: u8 = 5;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub config: AppConfig,
    pub theme: ThemeSnapshot,
    pub session: SessionStatus,
    pub categories: Vec<Category>,
    pub app_version: String,
    pub username: Option<String>,
    pub notice: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSaved {
    pub config: AppConfig,
    pub theme: ThemeSnapshot,
    pub message: String,
}

#[tauri::command]
pub fn bootstrap(state: State<'_, AppState>) -> Bootstrap {
    Bootstrap {
        config: state.config(),
        theme: state.theme(),
        session: state.session(),
        categories: state.categories(),
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        username: state.username(),
        notice: state.notice(),
    }
}

#[tauri::command]
pub async fn login(
    state: State<'_, AppState>,
    username: String,
    password: String,
    captcha: Option<String>,
) -> Result<LoginOutcome, AppError> {
    if username.trim().is_empty() || password.is_empty() {
        return Err(AppError::new(
            "validation",
            "Введите имя пользователя и пароль",
        ));
    }

    let client = state.client();
    let outcome = client
        .login(username.trim(), &password, captcha.as_deref())
        .await?;

    if let Err(error) = state.save_cookies() {
        warn!(%error, "could not persist cookies after login");
    }

    match &outcome {
        LoginOutcome::Success { .. } => {
            state.set_username(Some(username.trim()))?;
            let config = state.config();
            if config.remember_credentials {
                if let Err(error) = state.secrets.set(RUTRACKER_PASSWORD, &password) {
                    warn!(%error, "could not save password in secret store");
                }
            } else if let Err(error) = state.secrets.delete(RUTRACKER_PASSWORD) {
                warn!(%error, "could not clear saved password");
            }
            state.set_session(SessionStatus {
                authenticated: true,
                verified: true,
                username: Some(username.trim().to_owned()),
                message: Some("Вход выполнен".into()),
            });
            debug!("RuTracker login successful");
        }
        LoginOutcome::CaptchaRequired { message, .. } => {
            state.set_session(SessionStatus {
                authenticated: false,
                verified: false,
                username: None,
                message: Some(message.clone()),
            });
        }
        LoginOutcome::InvalidCredentials { message } => {
            state.set_session(SessionStatus {
                authenticated: false,
                verified: false,
                username: None,
                message: Some(message.clone()),
            });
        }
        LoginOutcome::Error { message } => {
            state.set_session(SessionStatus {
                authenticated: false,
                verified: false,
                username: None,
                message: Some(message.clone()),
            });
        }
    }

    Ok(outcome)
}

/// Opens the RuTracker login page in Firefox, watches the browser's cookie
/// database, and imports `bb_session` / `cf_clearance` once the user logs in.
/// Cloudflare sees a real Firefox fingerprint during the challenge, while the
/// rest of the application keeps using the native HTTP client.
#[tauri::command]
pub async fn browser_login(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<LoginPayload, AppError> {
    if !state.begin_external_login() {
        return Ok(LoginPayload::new(
            "pending",
            None,
            Some("Ожидание входа в Firefox уже запущено.".into()),
        ));
    }

    let result = external_login_flow(&state).await;
    state.finish_external_login();
    if let Ok(payload) = &result {
        // The invoking WebView handles the command result itself, but the
        // event also updates the UI when login was started from a dev hook.
        if let Err(error) = app.emit("browser-login", payload) {
            warn!(%error, "could not emit browser login result");
        }
    }
    result
}

async fn external_login_flow(state: &AppState) -> Result<LoginPayload, AppError> {
    let base = state.client().forum_base().clone();
    external_browser::launch_login(&base)?;
    debug!(url = %base, "waiting for Firefox cookies");

    let deadline = Instant::now() + FIREFOX_LOGIN_TIMEOUT;
    let mut last_verify = Instant::now() - FIREFOX_VERIFY_INTERVAL;
    let mut cloudflare_failures = 0u8;
    let mut last_signature = String::new();

    loop {
        if state.external_login_cancelled() {
            return Ok(LoginPayload::new(
                "cancelled",
                None,
                Some("Вход через Firefox отменён.".into()),
            ));
        }
        if Instant::now() >= deadline {
            return Ok(LoginPayload::new(
                "timeout",
                None,
                Some("Время ожидания входа через Firefox истекло. Попробуйте снова.".into()),
            ));
        }

        tokio::time::sleep(FIREFOX_POLL).await;

        let cookies = match external_browser::read_cookies(&base) {
            Ok(cookies) => cookies,
            Err(error) => return Err(error),
        };
        if !external_browser::has_cookie(&cookies, "bb_session") {
            continue;
        }
        if last_verify.elapsed() < FIREFOX_VERIFY_INTERVAL {
            continue;
        }
        last_verify = Instant::now();

        // Firefox can keep writing to the database while the user is on the
        // login page. Do not churn the jar when the cookies did not change.
        let signature = external_browser::cookie_signature(&cookies);
        if signature != last_signature {
            let imported = state.import_external_cookies(&cookies);
            debug!(imported, "imported Firefox cookies; checking session");
            last_signature = signature;
            // Persist immediately: the verification request may fail because
            // of the network, but the imported session must survive a restart.
            if let Err(error) = state.save_cookies() {
                warn!(%error, "could not persist Firefox cookies");
            }
        }
        let client = state.client();
        match client.session_status().await {
            Ok(session) if session.authenticated => {
                state.set_username(session.username.as_deref())?;
                let mut session = session;
                session.message = Some("Вход выполнен через Firefox".into());
                state.set_session(session.clone());
                return Ok(LoginPayload::new("success", Some(session), None));
            }
            Ok(_) => {
                // The user may still be typing credentials. Keep polling and
                // verify again when Firefox writes a new session cookie.
            }
            Err(ClientError::Cloudflare) => {
                cloudflare_failures = cloudflare_failures.saturating_add(1);
                if cloudflare_failures >= FIREFOX_VERIFY_ATTEMPTS {
                    return Ok(LoginPayload::new(
                        "error",
                        None,
                        Some(
                            "Firefox сохранил cookies, но Cloudflare всё ещё отклоняет запросы. \
                             Обновите страницу RuTracker в Firefox и нажмите «Войти через Firefox» ещё раз."
                                .into(),
                        ),
                    ));
                }
            }
            Err(error) => {
                warn!(%error, "session check after Firefox login failed");
            }
        }
    }
}

/// Imports an already logged-in Firefox session without opening a new window.
/// This is the path for users who prefer to log in in their normal browser and
/// then hand the resulting `bb_session` / `cf_clearance` cookies to the app.
#[tauri::command]
pub async fn import_firefox_session(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<LoginPayload, AppError> {
    if !state.begin_external_login() {
        return Ok(LoginPayload::new(
            "pending",
            None,
            Some("Ожидание входа в Firefox уже запущено.".into()),
        ));
    }

    let result = import_firefox_flow(&state).await;
    state.finish_external_login();
    if let Ok(payload) = &result {
        if let Err(error) = app.emit("browser-login", payload) {
            warn!(%error, "could not emit browser login result");
        }
    }
    result
}

async fn import_firefox_flow(state: &AppState) -> Result<LoginPayload, AppError> {
    let client = state.client();
    let base = client.forum_base().clone();
    let cookies = external_browser::read_cookies(&base)?;
    if !external_browser::has_cookie(&cookies, "bb_session") {
        return Ok(LoginPayload::new(
            "error",
            None,
            Some(
                "В Firefox не найдена сессия RuTracker. Войдите на rutracker.net в Firefox \
                 и повторите импорт."
                    .into(),
            ),
        ));
    }

    let imported = state.import_external_cookies(&cookies);
    if imported == 0 {
        return Ok(LoginPayload::new(
            "error",
            None,
            Some("Не удалось перенести cookies Firefox в приложение.".into()),
        ));
    }
    if let Err(error) = state.save_cookies() {
        warn!(%error, "could not persist Firefox cookies");
    }

    match client.session_status().await {
        Ok(session) if session.authenticated => {
            state.set_username(session.username.as_deref())?;
            let mut session = session;
            session.message = Some("Вход выполнен через Firefox".into());
            state.set_session(session.clone());
            Ok(LoginPayload::new("success", Some(session), None))
        }
        Ok(_) => Ok(LoginPayload::new(
            "error",
            None,
            Some(
                "Cookies Firefox импортированы, но сессия RuTracker недействительна. \
                 Откройте rutracker.net в Firefox, войдите заново и повторите импорт."
                    .into(),
            ),
        )),
        Err(error) => {
            // The cookies are already saved. Report a verified=false session so
            // the user can retry a search when the network recovers.
            let message = format!(
                "Cookies Firefox импортированы, но проверить сессию не удалось: {error}. \
                 Попробуйте выполнить поиск ещё раз."
            );
            let session = SessionStatus {
                authenticated: true,
                verified: false,
                username: state.username(),
                message: Some(message.clone()),
            };
            state.set_session(session.clone());
            Ok(LoginPayload::new("imported", Some(session), Some(message)))
        }
    }
}

#[tauri::command]
pub fn cancel_browser_login(state: State<'_, AppState>) {
    state.cancel_external_login();
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> Result<SessionStatus, AppError> {
    let client = state.client();
    if let Err(error) = client.logout().await {
        warn!(%error, "server logout failed; clearing local session");
    }
    if let Err(error) = state.save_cookies() {
        warn!(%error, "could not persist empty cookie jar");
    }
    state.cancel_external_login();
    state.set_username(None)?;
    if let Err(error) = state.secrets.delete(RUTRACKER_PASSWORD) {
        warn!(%error, "could not delete saved password");
    }
    let session = SessionStatus {
        authenticated: false,
        verified: true,
        username: None,
        message: Some("Вы вышли из RuTracker".into()),
    };
    state.set_session(session.clone());
    Ok(session)
}

#[tauri::command]
pub async fn check_session(state: State<'_, AppState>) -> Result<SessionStatus, AppError> {
    let client = state.client();
    let mut session = client.session_status().await?;
    if session.authenticated {
        session.username = state.username();
    }
    state.set_session(session.clone());
    Ok(session)
}

#[tauri::command]
pub async fn search(
    state: State<'_, AppState>,
    query: SearchQuery,
) -> Result<SearchPage, AppError> {
    let client = state.client();
    let page = client.search(&query).await?;
    if let Err(error) = state.save_cookies() {
        warn!(%error, "could not persist cookies after search");
    }
    Ok(page)
}

#[tauri::command]
pub async fn get_topic(
    state: State<'_, AppState>,
    id: u64,
    page: Option<u32>,
) -> Result<TopicDetail, AppError> {
    let client = state.client();
    let topic = client.topic(id, page.unwrap_or(0)).await?;
    if let Err(error) = state.save_cookies() {
        warn!(%error, "could not persist cookies after topic load");
    }
    Ok(topic)
}

#[tauri::command]
pub async fn get_torrent_files(
    state: State<'_, AppState>,
    id: u64,
) -> Result<TorrentListing, AppError> {
    let client = state.client();
    let bytes = client.torrent_bytes(id).await?;
    Ok(bencode::torrent_listing(&bytes)?)
}

#[tauri::command]
pub async fn download_torrent(
    state: State<'_, AppState>,
    id: u64,
    title: Option<String>,
) -> Result<DownloadResult, AppError> {
    let client = state.client();
    let bytes = client.torrent_bytes(id).await?;
    let config = state.config();
    let directory = config.download_dir_path();
    std::fs::create_dir_all(&directory).map_err(|error| {
        AppError::io(format!(
            "не удалось создать папку загрузок {}: {error}",
            directory.display()
        ))
    })?;
    let filename = safe_filename(title.as_deref(), id);
    let path = directory.join(&filename);
    rutracker_core::paths::atomic_write(&path, &bytes)?;

    Ok(DownloadResult {
        path: path.to_string_lossy().into_owned(),
        bytes: bytes.len() as u64,
        sent_to_client: None,
    })
}

#[tauri::command]
pub async fn send_torrent(
    state: State<'_, AppState>,
    id: u64,
    title: Option<String>,
) -> Result<String, AppError> {
    let config = state.config();
    if config.torrent_client.kind == TorrentClientKind::None {
        return Err(AppError::new(
            "torrent_client",
            "Сначала выберите qBittorrent или Transmission в настройках",
        ));
    }
    let client = state.client();
    let bytes = client.torrent_bytes(id).await?;
    let filename = safe_filename(title.as_deref(), id);
    let password = torrent_password(&state, config.torrent_client.kind);
    let message = torrent_client::send_torrent(
        &config.torrent_client,
        password.as_deref(),
        &filename,
        &bytes,
    )
    .await?;
    Ok(message)
}

#[tauri::command]
pub fn open_magnet(magnet: String) -> Result<(), AppError> {
    let url = Url::parse(magnet.trim())?;
    if url.scheme() != "magnet" {
        return Err(AppError::new("validation", "Это не magnet-ссылка"));
    }
    xdg_open(url.as_str())
}

/// Open a regular http(s) link in the system browser. Used for forum pages and
/// links inside topic descriptions so the webview never navigates away from
/// the application.
#[tauri::command]
pub fn open_url(url: String) -> Result<(), AppError> {
    let url = Url::parse(url.trim())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(AppError::new(
            "validation",
            "Можно открыть только http(s)-ссылку",
        ));
    }
    xdg_open(url.as_str())
}

/// Open a downloaded `.torrent` file or its folder with the system handler.
#[tauri::command]
pub fn open_path(path: String) -> Result<(), AppError> {
    let path = PathBuf::from(path);
    if !path.exists() {
        return Err(AppError::io(format!("файл не найден: {}", path.display())));
    }
    xdg_open(&path.to_string_lossy())
}

#[tauri::command]
pub async fn get_categories(
    state: State<'_, AppState>,
    refresh: Option<bool>,
) -> Result<Vec<Category>, AppError> {
    let cached = state.categories();
    if !refresh.unwrap_or(false) && !cached.is_empty() {
        return Ok(cached);
    }

    let client = state.client();
    match client.categories().await {
        Ok(categories) if !categories.is_empty() => {
            state.set_categories(categories.clone());
            Ok(categories)
        }
        Ok(_) => {
            let categories = fallback_categories();
            state.set_categories(categories.clone());
            Ok(categories)
        }
        Err(error) => {
            if cached.is_empty() {
                warn!(%error, "category loading failed; using static list");
                let categories = fallback_categories();
                state.set_categories(categories.clone());
                Ok(categories)
            } else {
                Err(error.into())
            }
        }
    }
}

#[tauri::command]
pub fn save_settings(
    state: State<'_, AppState>,
    app: AppHandle,
    config: AppConfig,
    proxy_password: Option<String>,
    torrent_password: Option<String>,
) -> Result<SettingsSaved, AppError> {
    config.validate()?;

    // Build the replacement client before touching the persisted settings so a
    // bad proxy URL cannot leave the application in a broken state.
    state.save_cookies()?;
    apply_secrets(&state, &config, proxy_password, torrent_password)?;
    let client = state.build_client_with(&config)?;

    save_config(&state.paths.config_file(), &config)?;
    state.set_config(config.clone());
    state.set_client(client);

    let authenticated = state.client().has_session_cookie();
    state.set_session(SessionStatus {
        authenticated,
        verified: false,
        username: state.username(),
        message: Some(if authenticated {
            "Настройки сохранены, сессия активна".into()
        } else {
            "Настройки сохранены".into()
        }),
    });

    state.start_theme_watcher(app);
    let theme = state.reload_theme()?;

    Ok(SettingsSaved {
        config,
        theme,
        message: "Настройки сохранены".into(),
    })
}

#[tauri::command]
pub async fn test_torrent_client(
    state: State<'_, AppState>,
    config: TorrentClientConfig,
    password: Option<String>,
) -> Result<TorrentClientTest, AppError> {
    config.validate()?;
    let password = password
        .filter(|value| !value.is_empty())
        .or_else(|| torrent_password(&state, config.kind));
    torrent_client::test_client(&config, password.as_deref())
        .await
        .map_err(AppError::from)
}

#[tauri::command]
pub fn refresh_theme(state: State<'_, AppState>) -> Result<ThemeSnapshot, AppError> {
    state.reload_theme()
}

#[tauri::command]
pub fn open_download_dir(state: State<'_, AppState>) -> Result<(), AppError> {
    let directory = state.config().download_dir_path();
    std::fs::create_dir_all(&directory)?;
    xdg_open(&directory.to_string_lossy())
}

fn apply_secrets(
    state: &AppState,
    config: &AppConfig,
    proxy_password: Option<String>,
    torrent_password: Option<String>,
) -> Result<(), AppError> {
    let proxy_in_use = config.proxy.enabled && !config.proxy.username.trim().is_empty();
    match proxy_password {
        Some(password) if proxy_in_use && !password.is_empty() => {
            state.secrets.set(PROXY_PASSWORD, &password)?;
        }
        Some(_) => state.secrets.delete(PROXY_PASSWORD)?,
        None if !proxy_in_use => state.secrets.delete(PROXY_PASSWORD)?,
        None => {}
    }

    let torrent_key = match config.torrent_client.kind {
        TorrentClientKind::Qbittorrent => Some(QBITTORRENT_PASSWORD),
        TorrentClientKind::Transmission => Some(TRANSMISSION_PASSWORD),
        TorrentClientKind::None => None,
    };
    match (torrent_password, torrent_key) {
        (Some(password), Some(key)) if !password.is_empty() => {
            state.secrets.set(key, &password)?;
        }
        (Some(_), Some(key)) => state.secrets.delete(key)?,
        // An empty field means "keep the stored password"; only an explicit
        // empty submission clears it.
        (None, Some(_)) => {}
        (_, None) => {
            // Clear both passwords when the torrent client is disabled.
            state.secrets.delete(QBITTORRENT_PASSWORD)?;
            state.secrets.delete(TRANSMISSION_PASSWORD)?;
        }
    }

    Ok(())
}

fn torrent_password(state: &AppState, kind: TorrentClientKind) -> Option<String> {
    match kind {
        TorrentClientKind::Qbittorrent => state.secrets.get(QBITTORRENT_PASSWORD),
        TorrentClientKind::Transmission => state.secrets.get(TRANSMISSION_PASSWORD),
        TorrentClientKind::None => None,
    }
}

fn safe_filename(title: Option<&str>, id: u64) -> String {
    let mut cleaned = String::new();
    if let Some(title) = title {
        for character in title.trim().chars().take(140) {
            if character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
            {
                cleaned.push('_');
            } else {
                cleaned.push(character);
            }
        }
    }
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        format!("rutracker-{id}.torrent")
    } else {
        format!("[rutracker.org] {cleaned} [{id}].torrent")
    }
}

fn xdg_open(target: &str) -> Result<(), AppError> {
    let mut command = std::process::Command::new("xdg-open");
    command
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match command.spawn() {
        Ok(_) => Ok(()),
        Err(error) => {
            // `xdg-open` is part of xdg-utils, but minimal Arch installs may
            // only have GLib's `gio`.
            let mut fallback = std::process::Command::new("gio");
            fallback
                .arg("open")
                .arg(target)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            fallback.spawn().map(|_| ()).map_err(|fallback_error| {
                AppError::io(format!(
                    "не удалось открыть {target}: xdg-open ({error}), gio ({fallback_error})"
                ))
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filenames_are_sanitized() {
        assert_eq!(
            safe_filename(Some("Фильм / сезон: 1?"), 42),
            "[rutracker.org] Фильм _ сезон_ 1_ [42].torrent"
        );
        assert_eq!(safe_filename(None, 7), "rutracker-7.torrent");
        assert!(!safe_filename(Some("../../etc/passwd"), 1).contains('/'));
    }
}
