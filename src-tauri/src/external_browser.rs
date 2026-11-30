//! Login through an installed browser.
//!
//! Cloudflare challenges embedded webviews and plain HTTP clients on many
//! networks. Firefox already has a real browser fingerprint and keeps its
//! clearance cookie in a local SQLite database, so the app opens a normal
//! Firefox window and imports the resulting `bb_session` / `cf_clearance`
//! cookies into the HTTP client.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest_cookie_store::RawCookie;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use tracing::{debug, warn};
use url::Url;

use crate::error::AppError;

const FALLBACK_FIREFOX_UA: &str =
    "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginPayload {
    pub status: String,
    pub session: Option<rutracker_client::models::SessionStatus>,
    pub message: Option<String>,
}

impl LoginPayload {
    pub fn new(
        status: &str,
        session: Option<rutracker_client::models::SessionStatus>,
        message: Option<String>,
    ) -> Self {
        Self {
            status: status.into(),
            session,
            message,
        }
    }
}

/// A cookie read from Firefox's `cookies.sqlite`.
#[derive(Debug, Clone)]
pub struct ExternalCookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub expires: i64,
}

impl ExternalCookie {
    pub fn to_raw_cookie(&self) -> RawCookie<'static> {
        let mut builder = RawCookie::build((self.name.clone(), self.value.clone()))
            .domain(self.domain.clone())
            .path(self.path.clone())
            .secure(self.secure)
            .http_only(self.http_only);
        if self.expires > 0 {
            if let Ok(expires) = cookie::time::OffsetDateTime::from_unix_timestamp(self.expires) {
                builder = builder.expires(expires);
            }
        }
        builder.build()
    }
}

/// The user agent Firefox reports. Cloudflare binds `cf_clearance` to the
/// browser's user agent, so the HTTP client has to use the same string.
pub fn firefox_user_agent() -> &'static str {
    static USER_AGENT: OnceLock<String> = OnceLock::new();
    USER_AGENT.get_or_init(|| detect_user_agent().unwrap_or_else(|| FALLBACK_FIREFOX_UA.into()))
}

fn detect_user_agent() -> Option<String> {
    let output = Command::new("firefox").arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text
        .split_whitespace()
        .find(|part| part.chars().next().is_some_and(|ch| ch.is_ascii_digit()))?
        .trim();
    let major = version.split('.').next()?;
    Some(format!(
        "Mozilla/5.0 (X11; Linux x86_64; rv:{major}.0) Gecko/20100101 Firefox/{version}"
    ))
}

/// Opens the RuTracker login page in a normal Firefox window. No private mode
/// is used: private-session cookies never reach `cookies.sqlite`.
pub fn launch_login(base: &Url) -> Result<(), AppError> {
    let target = base
        .join("login.php")
        .map_err(|error| AppError::new("browser", format!("некорректный адрес входа: {error}")))?;
    Command::new("firefox")
        .arg("--new-window")
        .arg(target.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| {
            debug!(url = %target, "opened Firefox for RuTracker login");
        })
        .map_err(|error| {
            AppError::new(
                "browser",
                format!(
                    "Не удалось запустить Firefox: {error}. Установите Firefox или запустите его вручную."
                ),
            )
        })
}

/// Reads RuTracker cookies from every known Firefox profile and picks the
/// first profile that contains cookies for the configured host. The database
/// is copied before it is opened because Firefox keeps it locked while running.
pub fn read_cookies(base: &Url) -> Result<Vec<ExternalCookie>, AppError> {
    let profiles = cookie_databases();
    if profiles.is_empty() {
        return Err(AppError::new(
            "browser",
            "Не найден профиль Firefox. Откройте Firefox хотя бы один раз и повторите вход.",
        ));
    }

    let mut last_error = None;
    for database in profiles {
        match read_cookies_from_database(&database, base) {
            Ok(cookies) if !cookies.is_empty() => return Ok(cookies),
            Ok(_) => {}
            Err(error) => {
                warn!(path = %database.display(), %error, "could not read Firefox cookies");
                last_error = Some(error);
            }
        }
    }

    if let Some(error) = last_error {
        // Profiles exist but none could be opened; this is a real error rather
        // than the normal "user has not logged in yet" state.
        return Err(AppError::new(
            "browser",
            format!("Не удалось прочитать cookies Firefox: {error}. Закройте Firefox и повторите."),
        ));
    }
    Ok(Vec::new())
}

pub fn has_cookie(cookies: &[ExternalCookie], name: &str) -> bool {
    cookies.iter().any(|cookie| cookie.name == name)
}

/// Stable fingerprint of the imported values. It is used to avoid replacing
/// the cookie jar on every poll while Firefox's database has not changed.
pub fn cookie_signature(cookies: &[ExternalCookie]) -> String {
    let mut values: Vec<_> = cookies
        .iter()
        .map(|cookie| {
            format!(
                "{}|{}|{}|{}|{}",
                cookie.domain, cookie.path, cookie.name, cookie.value, cookie.expires
            )
        })
        .collect();
    values.sort();
    values.join("\n")
}

fn read_cookies_from_database(database: &Path, base: &Url) -> Result<Vec<ExternalCookie>, String> {
    let temp = tempfile::Builder::new()
        .prefix("rutracker-firefox-cookies")
        .tempdir()
        .map_err(|error| format!("не удалось создать временный каталог: {error}"))?;
    let copy = temp.path().join("cookies.sqlite");
    fs::copy(database, &copy)
        .map_err(|error| format!("не удалось скопировать {}: {error}", database.display()))?;
    for suffix in ["-wal", "-shm"] {
        let source = PathBuf::from(format!("{}{suffix}", database.display()));
        if source.exists() {
            let target = PathBuf::from(format!("{}{suffix}", copy.display()));
            let _ = fs::copy(source, target);
        }
    }

    let connection = Connection::open_with_flags(
        &copy,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| format!("не удалось открыть cookies.sqlite: {error}"))?;
    let _ = connection.busy_timeout(Duration::from_millis(800));

    let mut statement = connection
        .prepare(
            "SELECT name, value, host, path, isSecure, isHttpOnly, expiry \
             FROM moz_cookies",
        )
        .map_err(|error| format!("не удалось прочитать таблицу cookies: {error}"))?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
            ))
        })
        .map_err(|error| format!("не удалось выполнить запрос cookies: {error}"))?;

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    let mut cookies = Vec::new();
    for row in rows {
        let (name, value, host, path, secure, http_only, expiry) =
            row.map_err(|error| format!("некорректная строка cookies: {error}"))?;
        if !domain_matches(base, &host) {
            continue;
        }
        if expiry != 0 && expiry < now {
            continue;
        }
        cookies.push(ExternalCookie {
            name,
            value,
            domain: host,
            path: if path.is_empty() { "/".into() } else { path },
            secure: secure != 0,
            http_only: http_only != 0,
            expires: expiry,
        });
    }
    Ok(cookies)
}

fn domain_matches(base: &Url, cookie_host: &str) -> bool {
    let Some(host) = base.host_str() else {
        return false;
    };
    let domain = cookie_host.trim_start_matches('.');
    host == domain || host.ends_with(&format!(".{domain}"))
}

fn cookie_databases() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(custom) = std::env::var_os("RUTRACKER_FIREFOX_PROFILE") {
        let path = PathBuf::from(custom);
        roots.push(if path.is_dir() {
            path
        } else {
            path.parent().map(Path::to_path_buf).unwrap_or(path)
        });
    }

    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));

    roots.extend([
        config_home.join("mozilla/firefox"),
        home.join(".mozilla/firefox"),
        home.join(".var/app/org.mozilla.firefox/.mozilla/firefox"),
        home.join("snap/firefox/common/.mozilla/firefox"),
    ]);

    let mut databases = Vec::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let database = entry.path().join("cookies.sqlite");
            if database.is_file() {
                databases.push(database);
            }
        }
    }

    databases.sort_by_key(|path| {
        fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    });
    databases.reverse();
    databases.dedup();
    databases
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_cookie_domains() {
        let base = Url::parse("https://rutracker.net/forum/").unwrap();
        assert!(domain_matches(&base, ".rutracker.net"));
        assert!(domain_matches(&base, "rutracker.net"));
        assert!(!domain_matches(&base, ".rutracker.org"));
        assert!(!domain_matches(&base, "example.com"));
    }

    #[test]
    fn builds_cookie_with_path_and_flags() {
        let cookie = ExternalCookie {
            name: "cf_clearance".into(),
            value: "abc".into(),
            domain: ".rutracker.net".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            expires: 0,
        }
        .to_raw_cookie();
        assert_eq!(cookie.name(), "cf_clearance");
        assert_eq!(cookie.value(), "abc");
        // The `cookie` crate normalizes the RFC 6265 leading dot away; the
        // cookie is still stored as a domain cookie because it has a Domain
        // attribute.
        assert_eq!(cookie.domain(), Some("rutracker.net"));
        assert_eq!(cookie.path(), Some("/"));
        assert!(cookie.secure().unwrap_or(false));
        assert!(cookie.http_only().unwrap_or(false));
    }

    #[test]
    fn session_cookies_survive_encrypted_jar_serialization() {
        use std::io::Cursor;

        let base = Url::parse("https://rutracker.net/forum/").unwrap();
        let mut store = reqwest_cookie_store::CookieStore::new();
        for cookie in [
            ExternalCookie {
                name: "bb_session".into(),
                value: "session-token".into(),
                domain: ".rutracker.net".into(),
                path: "/forum/".into(),
                secure: true,
                http_only: true,
                expires: 0,
            },
            ExternalCookie {
                name: "cf_clearance".into(),
                value: "clearance-token".into(),
                domain: ".rutracker.net".into(),
                path: "/".into(),
                secure: true,
                http_only: true,
                expires: 0,
            },
        ] {
            assert!(store.insert_raw(&cookie.to_raw_cookie(), &base).is_ok());
        }

        // `serde::json::save` drops session cookies; the application must use
        // the variant that keeps them, otherwise the login disappears after a
        // restart.
        let mut buffer = Vec::new();
        cookie_store::serde::json::save_incl_expired_and_nonpersistent(&store, &mut buffer)
            .unwrap();
        let loaded = cookie_store::serde::json::load(Cursor::new(buffer)).unwrap();
        let names: Vec<_> = loaded
            .get_request_values(&base)
            .map(|(name, _)| name)
            .collect();
        assert!(names.contains(&"bb_session"));
        assert!(names.contains(&"cf_clearance"));
    }

    #[test]
    fn reads_matching_cookies_from_a_firefox_database() {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("cookies.sqlite");
        {
            let connection = Connection::open(&database).unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE moz_cookies (
                        name TEXT, value TEXT, host TEXT, path TEXT,
                        isSecure INTEGER, isHttpOnly INTEGER, expiry INTEGER
                    );
                    INSERT INTO moz_cookies VALUES
                        ('bb_session', 'session-token', '.rutracker.net', '/forum/', 1, 1, 0),
                        ('cf_clearance', 'clearance-token', '.rutracker.net', '/', 1, 1, 4102444800),
                        ('foreign', 'other', '.example.com', '/', 0, 0, 0);",
                )
                .unwrap();
        }
        let base = Url::parse("https://rutracker.net/forum/").unwrap();
        let cookies = read_cookies_from_database(&database, &base).unwrap();
        assert_eq!(cookies.len(), 2);
        assert!(has_cookie(&cookies, "bb_session"));
        assert!(has_cookie(&cookies, "cf_clearance"));
        assert!(!cookies.iter().any(|cookie| cookie.name == "foreign"));
    }
}
