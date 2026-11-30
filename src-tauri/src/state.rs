use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use rutracker_client::models::{Category, SessionStatus};
use rutracker_client::{ClientConfig, RtClient};
use rutracker_core::paths::{atomic_write, read_optional};
use rutracker_core::{
    AppConfig, AppPaths, SecretStore, KEYRING_SERVICE, PROXY_PASSWORD, RUTRACKER_USERNAME,
};
use rutracker_theme::{
    watch_targets, ThemeLoader, ThemePaths, ThemeSnapshot, ThemeWatcher, WatchTarget,
};
use tauri::{AppHandle, Emitter, Manager};
use tracing::{debug, warn};

use crate::error::AppError;

/// Shared application state. Locks are deliberately short-lived; network
/// operations always run against a cloned `Arc<RtClient>`.
pub struct AppState {
    pub paths: AppPaths,
    pub secrets: SecretStore,
    pub theme_paths: ThemePaths,
    config: RwLock<AppConfig>,
    client: RwLock<Arc<RtClient>>,
    theme: RwLock<ThemeSnapshot>,
    categories: RwLock<Vec<Category>>,
    session: RwLock<SessionStatus>,
    notice: RwLock<Option<String>>,
    theme_watcher: Mutex<Option<ThemeWatcher>>,
    external_login_busy: AtomicBool,
    external_login_cancel: AtomicBool,
}

impl AppState {
    pub fn new(paths: AppPaths, config: AppConfig, theme: ThemeSnapshot) -> Result<Self, AppError> {
        paths.ensure()?;
        let secrets = SecretStore::new(KEYRING_SERVICE, &paths.data_dir)?;
        let cookies = load_cookies(&paths, &secrets);
        let client = build_client(&config, &secrets, cookies)?;
        let username = secrets.get(RUTRACKER_USERNAME);
        let authenticated = client.has_session_cookie();
        let session = SessionStatus {
            authenticated,
            verified: false,
            username: username.clone(),
            message: Some(if authenticated {
                "Сохранённая сессия RuTracker".into()
            } else {
                "Вход не выполнен".into()
            }),
        };

        Ok(Self {
            theme_paths: ThemePaths::discover(),
            paths,
            secrets,
            config: RwLock::new(config),
            client: RwLock::new(Arc::new(client)),
            theme: RwLock::new(theme),
            categories: RwLock::new(Vec::new()),
            session: RwLock::new(session),
            notice: RwLock::new(None),
            theme_watcher: Mutex::new(None),
            external_login_busy: AtomicBool::new(false),
            external_login_cancel: AtomicBool::new(false),
        })
    }

    pub fn config(&self) -> AppConfig {
        self.config
            .read()
            .map(|config| config.clone())
            .unwrap_or_default()
    }

    pub fn set_config(&self, config: AppConfig) {
        if let Ok(mut current) = self.config.write() {
            *current = config;
        }
    }

    pub fn client(&self) -> Arc<RtClient> {
        self.client
            .read()
            .map(|client| Arc::clone(&client))
            .expect("client lock poisoned")
    }

    pub fn set_client(&self, client: RtClient) {
        if let Ok(mut current) = self.client.write() {
            *current = Arc::new(client);
        }
    }

    pub fn theme(&self) -> ThemeSnapshot {
        self.theme
            .read()
            .map(|theme| theme.clone())
            .expect("theme lock poisoned")
    }

    pub fn set_theme(&self, theme: ThemeSnapshot) {
        if let Ok(mut current) = self.theme.write() {
            *current = theme;
        }
    }

    pub fn categories(&self) -> Vec<Category> {
        self.categories
            .read()
            .map(|categories| categories.clone())
            .unwrap_or_default()
    }

    pub fn set_categories(&self, categories: Vec<Category>) {
        if let Ok(mut current) = self.categories.write() {
            *current = categories;
        }
    }

    pub fn session(&self) -> SessionStatus {
        self.session
            .read()
            .map(|session| session.clone())
            .expect("session lock poisoned")
    }

    pub fn set_session(&self, session: SessionStatus) {
        if let Ok(mut current) = self.session.write() {
            *current = session;
        }
    }

    pub fn notice(&self) -> Option<String> {
        self.notice.read().ok().and_then(|notice| notice.clone())
    }

    pub fn set_notice(&self, notice: Option<String>) {
        if let Ok(mut current) = self.notice.write() {
            *current = notice;
        }
    }

    pub fn username(&self) -> Option<String> {
        self.secrets.get(RUTRACKER_USERNAME)
    }

    pub fn set_username(&self, username: Option<&str>) -> Result<(), AppError> {
        match username.filter(|value| !value.trim().is_empty()) {
            Some(username) => self.secrets.set(RUTRACKER_USERNAME, username.trim())?,
            None => self.secrets.delete(RUTRACKER_USERNAME)?,
        }
        Ok(())
    }

    pub fn save_cookies(&self) -> Result<(), AppError> {
        let client = self.client();
        let store = client
            .cookies()
            .lock()
            .map_err(|_| AppError::internal("cookie jar is poisoned"))?;
        let mut buffer = Vec::new();
        // `save` would drop session cookies (Firefox stores `bb_session` and
        // `cf_clearance` without an expiry), so persist every cookie and let
        // `load` filter expired entries on the next start.
        cookie_store::serde::json::save_incl_expired_and_nonpersistent(&store, &mut buffer)
            .map_err(|error| AppError::new("cookie", error.to_string()))?;
        drop(store);

        let encrypted = self.secrets.encrypt_bytes(&buffer)?;
        atomic_write(&self.paths.cookies_file(), &encrypted)?;
        debug!("saved encrypted cookie jar");
        Ok(())
    }

    /// Build a client for an unsaved configuration. Used by the settings
    /// command to validate proxy changes before they are persisted.
    pub fn build_client_with(&self, config: &AppConfig) -> Result<RtClient, AppError> {
        let cookies = load_cookies(&self.paths, &self.secrets);
        build_client(config, &self.secrets, cookies)
    }

    pub fn reload_theme(&self) -> Result<ThemeSnapshot, AppError> {
        let loader = ThemeLoader::with_paths(self.config().theme, self.theme_paths.clone());
        let snapshot = loader.load();
        self.set_theme(snapshot.clone());
        Ok(snapshot)
    }

    pub fn start_theme_watcher(&self, app: AppHandle) {
        let mut guard = match self.theme_watcher.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        // Drop the previous watcher before installing the new one.
        *guard = None;

        let mut targets = watch_targets(&self.theme_paths);
        if let Some(custom) = self.config().theme.custom_file {
            let path = rutracker_core::paths::expand_path(&custom);
            if path.is_file() {
                targets.push(WatchTarget::file(path));
            } else if let Some(parent) = path.parent() {
                if parent.is_dir() {
                    targets.push(WatchTarget::dir(parent, false));
                }
            }
        }

        let callback_app = app.clone();
        let callback = move || {
            let state = callback_app.state::<AppState>();
            match state.reload_theme() {
                Ok(snapshot) => {
                    if let Err(error) = callback_app.emit("theme-changed", snapshot) {
                        warn!(%error, "could not emit theme-changed");
                    }
                }
                Err(error) => warn!(%error, "theme reload failed"),
            }
        };

        match ThemeWatcher::start(targets, callback) {
            Ok(watcher) => {
                *guard = Some(watcher);
                debug!("theme watcher started");
            }
            Err(error) => warn!(%error, "could not start theme watcher"),
        }
    }

    pub fn stop_theme_watcher(&self) {
        if let Ok(mut guard) = self.theme_watcher.lock() {
            *guard = None;
        }
    }

    /// Returns true when this call claimed the external login slot. A second
    /// click while Firefox is already open returns false instead of starting a
    /// parallel poller.
    pub fn begin_external_login(&self) -> bool {
        if self.external_login_busy.swap(true, Ordering::SeqCst) {
            false
        } else {
            self.external_login_cancel.store(false, Ordering::SeqCst);
            true
        }
    }

    pub fn finish_external_login(&self) {
        self.external_login_busy.store(false, Ordering::SeqCst);
    }

    pub fn cancel_external_login(&self) {
        self.external_login_cancel.store(true, Ordering::SeqCst);
    }

    pub fn external_login_cancelled(&self) -> bool {
        self.external_login_cancel.load(Ordering::SeqCst)
    }

    /// Replaces the cookie jar with the cookies read from Firefox.
    pub fn import_external_cookies(
        &self,
        cookies: &[crate::external_browser::ExternalCookie],
    ) -> usize {
        let client = self.client();
        let base = client.forum_base().clone();
        client.clear_cookies();
        let mut imported = 0usize;
        for cookie in cookies {
            let raw = cookie.to_raw_cookie();
            if client.insert_cookie(&raw, &base) {
                imported += 1;
            }
        }
        debug!(imported, "imported cookies from Firefox");
        imported
    }
}

fn load_cookies(paths: &AppPaths, secrets: &SecretStore) -> reqwest_cookie_store::CookieStore {
    let Some(payload) = read_optional(&paths.cookies_file()).ok().flatten() else {
        return reqwest_cookie_store::CookieStore::new();
    };
    let plain = match secrets.decrypt_bytes(&payload) {
        Ok(plain) => plain,
        Err(error) => {
            warn!(%error, "could not decrypt cookie jar");
            return reqwest_cookie_store::CookieStore::new();
        }
    };
    match cookie_store::serde::json::load(Cursor::new(plain)) {
        Ok(store) => store,
        Err(error) => {
            warn!(%error, "could not parse cookie jar");
            reqwest_cookie_store::CookieStore::new()
        }
    }
}

pub fn build_client(
    config: &AppConfig,
    secrets: &SecretStore,
    cookies: reqwest_cookie_store::CookieStore,
) -> Result<RtClient, AppError> {
    config.validate()?;
    let proxy_password = secrets.get(PROXY_PASSWORD);
    let proxy_url = config.proxy.to_url(proxy_password.as_deref())?;
    let mut client_config = ClientConfig::new(&config.base_url, proxy_url)?;
    // Firefox's clearance cookie is bound to the user agent of the browser
    // that solved the challenge.
    client_config.user_agent = crate::external_browser::firefox_user_agent().to_owned();
    RtClient::new(client_config, cookies).map_err(AppError::from)
}
