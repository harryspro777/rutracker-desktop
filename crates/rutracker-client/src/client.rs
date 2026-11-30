use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, CONTENT_TYPE, REFERER};
use reqwest::{Client, Method, StatusCode};
use reqwest_cookie_store::CookieStoreMutex;
use tracing::{debug, warn};
use url::Url;

use crate::decode::{decode_page, encode_cp1251_form};
use crate::models::{
    CaptchaChallenge, Category, LoginOutcome, LoginPage, PendingLogin, SearchPage, SearchQuery,
    SessionStatus, TopicDetail,
};
use crate::parse::{parse_categories, parse_login_page, parse_search, parse_topic, parse_username};

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("сетевая ошибка: {0}")]
    Http(#[from] reqwest::Error),

    #[error("некорректный URL: {0}")]
    Url(#[from] url::ParseError),

    #[error("требуется авторизация на RuTracker")]
    NotAuthorized,

    #[error("страница не найдена или доступ запрещён (HTTP {0})")]
    HttpStatus(StatusCode),

    #[error("не удалось разобрать ответ RuTracker: {0}")]
    Parse(String),

    #[error("сервер вернул не .torrent файл")]
    InvalidTorrent,

    #[error("ошибка torrent-клиента: {0}")]
    TorrentClient(String),

    #[error("ошибка входа: {0}")]
    Login(String),

    #[error(
        "RuTracker требует проверку Cloudflare. Нажмите «Войти через Firefox» и пройдите проверку."
    )]
    Cloudflare,

    #[error("ошибка браузерного транспорта: {0}")]
    Transport(String),

    #[error("ошибка настроек: {0}")]
    Config(#[from] rutracker_core::CoreError),
}

impl ClientError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Http(_) | Self::Url(_) => "network",
            Self::NotAuthorized => "auth_required",
            Self::HttpStatus(_) => "http_status",
            Self::Parse(_) => "parse",
            Self::InvalidTorrent => "invalid_torrent",
            Self::TorrentClient(_) => "torrent_client",
            Self::Login(_) => "login",
            Self::Cloudflare => "cloudflare",
            Self::Transport(_) => "browser",
            Self::Config(_) => "config",
        }
    }
}

/// A request that should be executed by an external page transport. The
/// transport keeps the browser session, cookies and the browser TLS/HTTP
/// fingerprint. The desktop application normally uses a direct HTTP client
/// with cookies imported from Firefox instead.
#[derive(Debug, Clone)]
pub struct TransportRequest {
    pub method: Method,
    pub url: Url,
    pub body: Option<Vec<u8>>,
    pub content_type: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TransportResponse {
    pub status: u16,
    pub final_url: Option<String>,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

#[async_trait]
pub trait PageTransport: Send + Sync {
    async fn fetch(&self, request: TransportRequest) -> Result<TransportResponse, ClientError>;
}

/// User agent used by the direct HTTP client. The desktop application replaces
/// it with the installed Firefox version so Cloudflare's `cf_clearance`
/// cookie, which is bound to the browser user agent, stays valid.
pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) \
AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Safari/605.1.15";

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub base_url: Url,
    pub proxy_url: Option<String>,
    pub user_agent: String,
    pub timeout: Duration,
}

impl ClientConfig {
    pub fn new(base_url: &str, proxy_url: Option<String>) -> Result<Self, ClientError> {
        let base_url = normalize_forum_url(Url::parse(base_url.trim())?);
        Ok(Self {
            base_url,
            proxy_url,
            user_agent: DEFAULT_USER_AGENT.into(),
            timeout: Duration::from_secs(30),
        })
    }
}

fn normalize_forum_url(mut url: Url) -> Url {
    url.set_query(None);
    url.set_fragment(None);
    let path = url.path().trim_end_matches('/');
    if path.ends_with("/forum") {
        url.set_path(&format!("{path}/"));
    } else {
        url.set_path(&format!("{path}/forum/"));
    }
    url
}

pub struct RtClient {
    forum_base: Url,
    http: Client,
    cookies: Arc<CookieStoreMutex>,
    pending_login: Mutex<Option<PendingLogin>>,
    transport: RwLock<Option<Arc<dyn PageTransport>>>,
}

impl std::fmt::Debug for RtClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RtClient")
            .field("forum_base", &self.forum_base)
            .finish_non_exhaustive()
    }
}

impl RtClient {
    pub fn new(
        config: ClientConfig,
        cookie_store: reqwest_cookie_store::CookieStore,
    ) -> Result<Self, ClientError> {
        let cookies = Arc::new(CookieStoreMutex::new(cookie_store));
        let mut builder = Client::builder()
            .cookie_provider(Arc::clone(&cookies))
            .user_agent(config.user_agent)
            .timeout(config.timeout)
            .redirect(reqwest::redirect::Policy::limited(10))
            .gzip(true)
            .brotli(true)
            .deflate(true)
            .default_headers({
                let mut headers = reqwest::header::HeaderMap::new();
                headers.insert(
                    ACCEPT_LANGUAGE,
                    "ru-RU,ru;q=0.9,en;q=0.6".parse().expect("valid header"),
                );
                headers.insert(
                    ACCEPT,
                    "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"
                        .parse()
                        .expect("valid header"),
                );
                headers.insert(
                    REFERER,
                    config.base_url.as_str().parse().expect("valid referer"),
                );
                headers
            });

        if let Some(proxy) = config.proxy_url.as_deref() {
            debug!("using configured proxy");
            builder = builder.proxy(reqwest::Proxy::all(proxy)?);
        }

        let http = builder.build()?;
        Ok(Self {
            forum_base: config.base_url,
            http,
            cookies,
            pending_login: Mutex::new(None),
            transport: RwLock::new(None),
        })
    }

    pub fn forum_base(&self) -> &Url {
        &self.forum_base
    }

    pub fn cookies(&self) -> &Arc<CookieStoreMutex> {
        &self.cookies
    }

    /// Routes subsequent page requests through an embedded browser session.
    /// Direct HTTP remains the fallback when no transport is installed.
    pub fn set_transport(&self, transport: Arc<dyn PageTransport>) {
        if let Ok(mut slot) = self.transport.write() {
            *slot = Some(transport);
        }
    }

    pub fn clear_transport(&self) {
        if let Ok(mut slot) = self.transport.write() {
            *slot = None;
        }
    }

    pub fn has_transport(&self) -> bool {
        self.transport
            .read()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
    }

    fn transport(&self) -> Option<Arc<dyn PageTransport>> {
        self.transport.read().ok().and_then(|slot| slot.clone())
    }

    /// Inserts a cookie imported from an external browser into the reqwest
    /// cookie jar. The source and destination both use the `cookie` 0.18
    /// crate.
    pub fn insert_cookie(
        &self,
        cookie: &reqwest_cookie_store::RawCookie<'_>,
        request_url: &Url,
    ) -> bool {
        self.cookies
            .lock()
            .map(|mut store| store.insert_raw(cookie, request_url).is_ok())
            .unwrap_or(false)
    }

    pub fn clear_cookies(&self) {
        if let Ok(mut store) = self.cookies.lock() {
            store.clear();
        }
    }

    pub fn has_session_cookie(&self) -> bool {
        let Ok(store) = self.cookies.lock() else {
            return false;
        };
        let has_session = store
            .get_request_values(&self.forum_base)
            .any(|(name, _)| name == "bb_session");
        has_session
    }

    fn url(&self, path: &str) -> Result<Url, ClientError> {
        self.forum_base.join(path).map_err(ClientError::from)
    }

    async fn get_text(&self, url: Url) -> Result<PageResponse, ClientError> {
        let raw = self.fetch_raw(Method::GET, url, None, None).await?;
        self.read_page(raw)
    }

    async fn post_form_cp1251(
        &self,
        url: Url,
        fields: &[(String, String)],
    ) -> Result<PageResponse, ClientError> {
        let body = encode_cp1251_form(fields).into_bytes();
        let raw = self
            .fetch_raw(
                Method::POST,
                url,
                Some(body),
                Some("application/x-www-form-urlencoded"),
            )
            .await?;
        self.read_page(raw)
    }

    async fn fetch_raw(
        &self,
        method: Method,
        url: Url,
        body: Option<Vec<u8>>,
        content_type: Option<&str>,
    ) -> Result<RawResponse, ClientError> {
        if let Some(transport) = self.transport() {
            let response = transport
                .fetch(TransportRequest {
                    method,
                    url,
                    body,
                    content_type: content_type.map(str::to_owned),
                })
                .await?;
            let status =
                StatusCode::from_u16(response.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            return Ok(RawResponse {
                status,
                final_url: response.final_url.unwrap_or_default(),
                content_type: response.content_type,
                bytes: response.body,
            });
        }

        let mut request = self.http.request(method, url);
        if let Some(body) = body {
            request = request
                .header(
                    CONTENT_TYPE,
                    content_type.unwrap_or("application/octet-stream"),
                )
                .body(body);
        }
        let response = request.send().await?;
        let status = response.status();
        let final_url = response.url().to_string();
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let bytes = response.bytes().await?.to_vec();
        Ok(RawResponse {
            status,
            final_url,
            content_type,
            bytes,
        })
    }

    fn read_page(&self, raw: RawResponse) -> Result<PageResponse, ClientError> {
        let status = raw.status;
        if !status.is_success() {
            if is_cloudflare_challenge(status, &raw.bytes) {
                return Err(ClientError::Cloudflare);
            }
            return Err(ClientError::HttpStatus(status));
        }
        let final_url = raw.final_url;
        let content_type = raw.content_type;
        let bytes = raw.bytes;
        let decoded = decode_page(&bytes, content_type.as_deref(), encoding_rs::WINDOWS_1251);
        if decoded.had_errors {
            warn!(
                encoding = decoded.encoding,
                "page decoding produced replacement characters"
            );
        }
        Ok(PageResponse {
            text: decoded.text,
            status,
            final_url,
            content_type,
        })
    }

    pub async fn login(
        &self,
        username: &str,
        password: &str,
        captcha: Option<&str>,
    ) -> Result<LoginOutcome, ClientError> {
        let mut pending = self
            .pending_login
            .lock()
            .map_err(|_| ClientError::Login("состояние входа повреждено".into()))?
            .clone();

        if pending
            .as_ref()
            .map(|value| value.username != username || value.password != password)
            .unwrap_or(false)
        {
            pending = None;
        }

        let page = match pending.as_ref() {
            None => {
                let login_page = self.get_text(self.url("login.php")?).await?;
                if login_page.text.contains("bb_session") {
                    return Ok(LoginOutcome::Success {
                        username: Some(username.to_owned()),
                    });
                }
                let parsed = parse_login_page(&login_page.text, &self.forum_base);
                if parsed.captcha_image.is_some() && captcha.unwrap_or("").is_empty() {
                    let pending_login = PendingLogin {
                        username: username.to_owned(),
                        password: password.to_owned(),
                        action: parsed.action.clone(),
                        hidden: parsed.hidden.clone(),
                        captcha: true,
                    };
                    *self
                        .pending_login
                        .lock()
                        .map_err(|_| ClientError::Login("состояние входа повреждено".into()))? =
                        Some(pending_login);
                    return Ok(self
                        .captcha_outcome(parsed.captcha_image.as_deref(), "Введите код с картинки")
                        .await);
                }
                parsed
            }
            Some(value) => LoginPage {
                action: value.action.clone(),
                hidden: value.hidden.clone(),
                captcha_image: None,
            },
        };

        let action = Url::parse(&page.action)
            .or_else(|_| self.forum_base.join(&page.action))
            .map_err(|_| ClientError::Login("некорректный адрес формы входа".into()))?;

        let mut fields: Vec<(String, String)> = page
            .hidden
            .into_iter()
            .filter(|(key, _)| {
                !matches!(
                    key.as_str(),
                    "login_username" | "login_password" | "login" | "cap_code"
                )
            })
            .collect();
        fields.push(("login_username".into(), username.to_owned()));
        fields.push(("login_password".into(), password.to_owned()));
        fields.push(("login".into(), "Вход".into()));
        if let Some(code) = captcha.filter(|value| !value.trim().is_empty()) {
            fields.push(("cap_code".into(), code.trim().to_owned()));
        }

        let response = self.post_form_cp1251(action, &fields).await?;
        let text = &response.text;
        let lower = text.to_lowercase();

        if self.has_session_cookie() && !is_login_form(text) {
            *self
                .pending_login
                .lock()
                .map_err(|_| ClientError::Login("состояние входа повреждено".into()))? = None;
            return Ok(LoginOutcome::Success {
                username: Some(username.to_owned()),
            });
        }

        let parsed = parse_login_page(text, &self.forum_base);
        let captcha_needed = parsed.captcha_image.is_some()
            || lower.contains("код подтверждения")
            || lower.contains("cap_code");
        if captcha_needed {
            *self
                .pending_login
                .lock()
                .map_err(|_| ClientError::Login("состояние входа повреждено".into()))? =
                Some(PendingLogin {
                    username: username.to_owned(),
                    password: password.to_owned(),
                    action: parsed.action.clone(),
                    hidden: parsed.hidden.clone(),
                    captcha: true,
                });
            let message = if lower.contains("неверный код") {
                "Неверный код подтверждения. Попробуйте ещё раз."
            } else {
                "RuTracker просит ввести код с картинки."
            };
            return Ok(self
                .captcha_outcome(parsed.captcha_image.as_deref(), message)
                .await);
        }

        if lower.contains("неверный пароль")
            || lower.contains("неверное имя")
            || lower.contains("неверный логин")
            || lower.contains("не найдено")
        {
            return Ok(LoginOutcome::InvalidCredentials {
                message: "Неверное имя пользователя или пароль.".into(),
            });
        }
        if lower.contains("забанен") || lower.contains("заблокирован") {
            return Ok(LoginOutcome::Error {
                message: "Аккаунт заблокирован или вход запрещён.".into(),
            });
        }

        if is_login_form(text) {
            return Ok(LoginOutcome::Error {
                message: "RuTracker не принял форму входа. Проверьте логин и пароль.".into(),
            });
        }

        if self.has_session_cookie() {
            return Ok(LoginOutcome::Success {
                username: Some(username.to_owned()),
            });
        }

        Ok(LoginOutcome::Error {
            message: "Не удалось подтвердить вход: сервер не выдал сессионную cookie.".into(),
        })
    }

    async fn captcha_outcome(&self, image_url: Option<&str>, message: &str) -> LoginOutcome {
        let image_data_url = match image_url {
            Some(url) => self.fetch_captcha(url).await.ok().flatten(),
            None => None,
        };
        LoginOutcome::CaptchaRequired {
            challenge: CaptchaChallenge {
                image_data_url,
                hint: "Обновите страницу входа, если код не читается.".into(),
            },
            message: message.to_owned(),
        }
    }

    async fn fetch_captcha(&self, url: &str) -> Result<Option<String>, ClientError> {
        let url = Url::parse(url)
            .or_else(|_| self.forum_base.join(url))
            .map_err(ClientError::from)?;
        let raw = self.fetch_raw(Method::GET, url, None, None).await?;
        if !raw.status.is_success() {
            return Ok(None);
        }
        let content_type = raw.content_type.unwrap_or_else(|| "image/png".to_owned());
        let bytes = raw.bytes;
        if bytes.len() > 2 * 1024 * 1024 {
            return Ok(None);
        }
        let mime = if content_type.starts_with("image/") {
            content_type
        } else {
            "image/png".into()
        };
        Ok(Some(format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        )))
    }

    pub async fn logout(&self) -> Result<(), ClientError> {
        let _ = self.get_text(self.url("login.php?logout=1")?).await;
        self.clear_cookies();
        Ok(())
    }

    pub async fn session_status(&self) -> Result<SessionStatus, ClientError> {
        if !self.has_session_cookie() {
            return Ok(SessionStatus {
                authenticated: false,
                verified: true,
                username: None,
                message: Some("Вход не выполнен".into()),
            });
        }
        let page = self.get_text(self.url("index.php")?).await?;
        let text = &page.text;
        let username = parse_username(text);
        // A logout link is the most reliable marker of an authenticated
        // session; the username link is a fallback for themes that hide it.
        let authenticated =
            text.contains("login.php?logout=") || (username.is_some() && !is_login_form(text));
        Ok(SessionStatus {
            authenticated,
            verified: true,
            username,
            message: if authenticated {
                Some("Сессия активна".into())
            } else {
                Some("Сессия истекла — войдите снова".into())
            },
        })
    }

    pub async fn search(&self, query: &SearchQuery) -> Result<SearchPage, ClientError> {
        let mut fields = Vec::new();
        let forums: Vec<String> = if query.forums.is_empty() {
            vec!["-1".into()]
        } else {
            query.forums.clone()
        };
        for forum in &forums {
            fields.push(("f[]".to_owned(), forum.clone()));
        }
        fields.push(("nm".into(), query.query.clone()));
        fields.push(("o".into(), query.sort.tracker_value().into()));
        fields.push(("s".into(), query.order.tracker_value().into()));
        fields.push(("tm".into(), query.time.tracker_value().into()));
        fields.push(("start".into(), (query.page * 50).to_string()));

        let response = self
            .post_form_cp1251(self.url("tracker.php")?, &fields)
            .await?;
        if is_login_form(&response.text) && !response.text.contains("id=\"tor-tbl\"") {
            return Err(ClientError::NotAuthorized);
        }
        let page = parse_search(&response.text, &self.forum_base, query);
        debug!(items = page.items.len(), page = query.page, "search parsed");
        Ok(page)
    }

    pub async fn topic(&self, id: u64, page: u32) -> Result<TopicDetail, ClientError> {
        let url = self.url(&format!("viewtopic.php?t={id}&start={}", page * 30))?;
        let response = self.get_text(url).await?;
        if is_login_form(&response.text) && !response.text.contains("id=\"topic-title\"") {
            return Err(ClientError::NotAuthorized);
        }
        Ok(parse_topic(&response.text, &self.forum_base, id, page))
    }

    pub async fn categories(&self) -> Result<Vec<Category>, ClientError> {
        let response = self.get_text(self.url("tracker.php")?).await?;
        let categories = parse_categories(&response.text);
        if categories.is_empty() {
            debug!("category selector not found on tracker page");
        }
        Ok(categories)
    }

    pub async fn torrent_bytes(&self, id: u64) -> Result<Vec<u8>, ClientError> {
        let url = self.url(&format!("dl.php?t={id}"))?;
        let raw = self.fetch_raw(Method::GET, url, None, None).await?;
        if !raw.status.is_success() {
            if is_cloudflare_challenge(raw.status, &raw.bytes) {
                return Err(ClientError::Cloudflare);
            }
            return Err(ClientError::HttpStatus(raw.status));
        }
        let content_type = raw.content_type.unwrap_or_default().to_ascii_lowercase();
        let bytes = raw.bytes;
        if content_type.contains("text/html") || bytes.first() != Some(&b'd') {
            if is_login_form(&String::from_utf8_lossy(&bytes)) {
                return Err(ClientError::NotAuthorized);
            }
            return Err(ClientError::InvalidTorrent);
        }
        Ok(bytes)
    }
}

#[derive(Debug, Clone)]
struct PageResponse {
    text: String,
    #[allow(dead_code)]
    status: StatusCode,
    #[allow(dead_code)]
    final_url: String,
    #[allow(dead_code)]
    content_type: Option<String>,
}

#[derive(Debug)]
struct RawResponse {
    status: StatusCode,
    final_url: String,
    content_type: Option<String>,
    bytes: Vec<u8>,
}

fn is_login_form(html: &str) -> bool {
    html.contains("name=\"login_username\"") || html.contains("name='login_username'")
}

/// Cloudflare answers automated clients with a 403/429/503 challenge page
/// instead of the RuTracker HTML. We surface a dedicated error so the UI can
/// offer the embedded browser login.
fn is_cloudflare_challenge(status: StatusCode, bytes: &[u8]) -> bool {
    if !matches!(status.as_u16(), 403 | 429 | 503) {
        return false;
    }
    let sample = &bytes[..bytes.len().min(16 * 1024)];
    let text = String::from_utf8_lossy(sample).to_ascii_lowercase();
    text.contains("just a moment")
        || text.contains("challenge-platform")
        || text.contains("cf-chl")
        || text.contains("verify you are human")
        || (text.contains("cloudflare") && text.contains("attention required"))
}

pub fn fallback_categories() -> Vec<Category> {
    const ROOT: &[(&str, &str, &str)] = &[
        ("22", "Наше кино", "Кино, Видео и ТВ"),
        ("7", "Зарубежное кино", "Кино, Видео и ТВ"),
        ("124", "Арт-хаус и авторское кино", "Кино, Видео и ТВ"),
        ("9", "Русские сериалы", "Сериалы"),
        ("189", "Зарубежные сериалы", "Сериалы"),
        (
            "46",
            "Документальные фильмы и телепередачи",
            "Документалистика и юмор",
        ),
        ("255", "Спортивные турниры, фильмы и передачи", "Спорт"),
        ("21", "Книги и журналы", "Книги и журналы"),
        (
            "409",
            "Классическая и современная академическая музыка",
            "Музыка",
        ),
        ("1698", "Зарубежный Rock", "Рок-музыка"),
        ("1716", "Зарубежный Metal", "Рок-музыка"),
        ("5", "Игры для Windows", "Игры"),
        ("899", "Игры для Linux", "Игры"),
        ("1376", "Linux, Unix и другие ОС", "Программы и Дизайн"),
        (
            "1052",
            "Веб-разработка и Программирование",
            "Программы и Дизайн",
        ),
        (
            "285",
            "Приложения для мобильных устройств",
            "Мобильные устройства",
        ),
        ("10", "Разное (раздачи)", "Разное"),
    ];
    ROOT.iter()
        .map(|(id, name, group)| Category {
            id: (*id).to_owned(),
            name: (*name).to_owned(),
            group: (*group).to_owned(),
            depth: 0,
            has_subforums: false,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_base_urls() {
        assert_eq!(
            normalize_forum_url(Url::parse("https://rutracker.org").unwrap()).as_str(),
            "https://rutracker.org/forum/"
        );
        assert_eq!(
            normalize_forum_url(Url::parse("https://rutracker.org/forum").unwrap()).as_str(),
            "https://rutracker.org/forum/"
        );
        assert_eq!(
            normalize_forum_url(Url::parse("https://mirror.example/forum/").unwrap()).as_str(),
            "https://mirror.example/forum/"
        );
    }

    #[test]
    fn fallback_categories_are_present() {
        let categories = fallback_categories();
        assert!(categories.iter().any(|category| category.id == "7"));
    }
}
