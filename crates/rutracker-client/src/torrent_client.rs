use std::time::Duration;

use base64::Engine;
use reqwest::header::{HeaderMap, HeaderValue, REFERER};
use reqwest::multipart;
use reqwest::Client;
use rutracker_core::{TorrentClientConfig, TorrentClientKind};
use serde_json::json;

use crate::client::ClientError;
use crate::models::TorrentClientTest;

pub async fn send_torrent(
    config: &TorrentClientConfig,
    password: Option<&str>,
    filename: &str,
    bytes: &[u8],
) -> Result<String, ClientError> {
    match config.kind {
        TorrentClientKind::None => Err(ClientError::TorrentClient(
            "торрент-клиент не настроен".into(),
        )),
        TorrentClientKind::Qbittorrent => send_qbittorrent(config, password, filename, bytes).await,
        TorrentClientKind::Transmission => send_transmission(config, password, bytes).await,
    }
}

pub async fn test_client(
    config: &TorrentClientConfig,
    password: Option<&str>,
) -> Result<TorrentClientTest, ClientError> {
    match config.kind {
        TorrentClientKind::None => Ok(TorrentClientTest {
            ok: false,
            message: "Торрент-клиент не выбран".into(),
        }),
        TorrentClientKind::Qbittorrent => {
            let client = http_client()?;
            let url = config.endpoint("/api/v2/auth/login")?;
            let response = client
                .post(url.clone())
                .header(REFERER, url.as_str())
                .form(&[
                    ("username", config.username.as_str()),
                    ("password", password.unwrap_or("")),
                ])
                .send()
                .await?;
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            let ok = status.is_success() && text.contains("Ok.");
            Ok(TorrentClientTest {
                ok,
                message: if ok {
                    "qBittorrent WebUI доступен".into()
                } else {
                    format!("qBittorrent ответил HTTP {status}: {}", text.trim())
                },
            })
        }
        TorrentClientKind::Transmission => {
            let client = http_client()?;
            match transmission_rpc(&client, config, password, json!({"method": "session-get"}))
                .await
            {
                Ok(_) => Ok(TorrentClientTest {
                    ok: true,
                    message: "Transmission RPC доступен".into(),
                }),
                Err(error) => Ok(TorrentClientTest {
                    ok: false,
                    message: error.to_string(),
                }),
            }
        }
    }
}

fn http_client() -> Result<Client, ClientError> {
    Ok(Client::builder()
        .timeout(Duration::from_secs(20))
        .cookie_store(true)
        .build()?)
}

async fn send_qbittorrent(
    config: &TorrentClientConfig,
    password: Option<&str>,
    filename: &str,
    bytes: &[u8],
) -> Result<String, ClientError> {
    let client = http_client()?;
    let login_url = config.endpoint("/api/v2/auth/login")?;
    let login = client
        .post(login_url.clone())
        .header(REFERER, login_url.as_str())
        .form(&[
            ("username", config.username.as_str()),
            ("password", password.unwrap_or("")),
        ])
        .send()
        .await?;
    let status = login.status();
    let login_text = login.text().await.unwrap_or_default();
    if !status.is_success() || !login_text.contains("Ok.") {
        return Err(ClientError::TorrentClient(format!(
            "qBittorrent: не удалось войти (HTTP {status}, {})",
            login_text.trim()
        )));
    }

    let add_url = config.endpoint("/api/v2/torrents/add")?;
    let part = multipart::Part::bytes(bytes.to_vec())
        .file_name(filename.to_owned())
        .mime_str("application/x-bittorrent")?;
    let form = multipart::Form::new().part("torrents", part);
    let response = client
        .post(add_url.clone())
        .header(REFERER, add_url.as_str())
        .multipart(form)
        .send()
        .await?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if status.is_success() && (text.contains("Ok.") || text.trim().is_empty()) {
        Ok("qBittorrent: торрент добавлен".into())
    } else {
        Err(ClientError::TorrentClient(format!(
            "qBittorrent: HTTP {status}, {}",
            text.trim()
        )))
    }
}

async fn send_transmission(
    config: &TorrentClientConfig,
    password: Option<&str>,
    bytes: &[u8],
) -> Result<String, ClientError> {
    let client = http_client()?;
    let metainfo = base64::engine::general_purpose::STANDARD.encode(bytes);
    let payload = json!({
        "method": "torrent-add",
        "arguments": {
            "metainfo": metainfo,
            "paused": false
        }
    });
    let response = transmission_rpc(&client, config, password, payload).await?;
    let result = response
        .get("result")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if result != "success" {
        return Err(ClientError::TorrentClient(format!(
            "Transmission: {}",
            result
        )));
    }
    let arguments = response.get("arguments").cloned().unwrap_or_default();
    if arguments.get("torrent-added").is_some() {
        Ok("Transmission: торрент добавлен".into())
    } else if arguments.get("torrent-duplicate").is_some() {
        Ok("Transmission: торрент уже добавлен".into())
    } else {
        Ok("Transmission: запрос принят".into())
    }
}

async fn transmission_rpc(
    client: &Client,
    config: &TorrentClientConfig,
    password: Option<&str>,
    payload: serde_json::Value,
) -> Result<serde_json::Value, ClientError> {
    let url = config.endpoint("/transmission/rpc")?;
    let mut session_id: Option<HeaderValue> = None;

    for attempt in 0..3 {
        let mut request = client.post(url.clone()).json(&payload);
        if !config.username.trim().is_empty() {
            request = request.basic_auth(config.username.trim(), Some(password.unwrap_or("")));
        }
        if let Some(value) = &session_id {
            request = request.header("X-Transmission-Session-Id", value);
        }

        let response = request.send().await?;
        if response.status() == reqwest::StatusCode::CONFLICT {
            session_id = response.headers().get("X-Transmission-Session-Id").cloned();
            if session_id.is_none() {
                return Err(ClientError::TorrentClient(
                    "Transmission не вернул X-Transmission-Session-Id".into(),
                ));
            }
            if attempt == 2 {
                return Err(ClientError::TorrentClient(
                    "Transmission: не удалось согласовать RPC-сессию".into(),
                ));
            }
            continue;
        }

        let status = response.status();
        let bytes = response.bytes().await?;
        if !status.is_success() {
            return Err(ClientError::TorrentClient(format!(
                "Transmission: HTTP {status}"
            )));
        }
        return serde_json::from_slice(&bytes)
            .map_err(|error| ClientError::TorrentClient(format!("Transmission JSON: {error}")));
    }

    Err(ClientError::TorrentClient(
        "Transmission: превышено число попыток".into(),
    ))
}

#[allow(dead_code)]
fn _headers() -> HeaderMap {
    HeaderMap::new()
}
