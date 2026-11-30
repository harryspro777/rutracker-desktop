use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, Generate, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use tracing::{debug, warn};

use crate::error::{CoreError, Result};
use crate::paths::{atomic_write, read_optional};

pub const RUTRACKER_USERNAME: &str = "rutracker-username";
pub const RUTRACKER_PASSWORD: &str = "rutracker-password";
pub const PROXY_PASSWORD: &str = "proxy-password";
pub const QBITTORRENT_PASSWORD: &str = "qbittorrent-password";
pub const TRANSMISSION_PASSWORD: &str = "transmission-password";

const MAGIC: &[u8; 4] = b"RTD1";
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

/// AES-256-GCM helper used for the encrypted fallback file and cookie jar.
///
/// The master key lives next to the encrypted data with mode 0600. This is the
/// documented fallback for systems without a working Secret Service; on normal
/// desktops the keyring remains the primary storage for passwords.
#[derive(Debug, Clone)]
pub struct LocalCipher {
    cipher: Aes256Gcm,
}

impl LocalCipher {
    pub fn new(data_dir: &Path) -> Result<Self> {
        let key_path = data_dir.join(".local-key");
        let key = match read_optional(&key_path).map_err(|e| CoreError::io(&key_path, e))? {
            Some(bytes) if bytes.len() == KEY_LEN => bytes,
            Some(bytes) => {
                return Err(CoreError::Crypto(format!(
                    "файл ключа {} повреждён ({} байт вместо {})",
                    key_path.display(),
                    bytes.len(),
                    KEY_LEN
                )))
            }
            None => {
                let mut key = vec![0u8; KEY_LEN];
                getrandom::fill(&mut key).map_err(|e| {
                    CoreError::Crypto(format!("не удалось получить случайные байты: {e}"))
                })?;
                atomic_write(&key_path, &key)?;
                debug!(path = %key_path.display(), "created local encryption key");
                key
            }
        };

        let cipher = Aes256Gcm::new_from_slice(&key)
            .map_err(|e| CoreError::Crypto(format!("не удалось создать AES-ключ: {e}")))?;
        Ok(Self { cipher })
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> Result<Vec<u8>> {
        let nonce = Nonce::generate();
        let ciphertext = self
            .cipher
            .encrypt(&nonce, plaintext)
            .map_err(|e| CoreError::Crypto(format!("ошибка шифрования: {e}")))?;
        let mut output = Vec::with_capacity(MAGIC.len() + NONCE_LEN + ciphertext.len());
        output.extend_from_slice(MAGIC);
        output.extend_from_slice(&nonce);
        output.extend_from_slice(&ciphertext);
        Ok(output)
    }

    pub fn decrypt(&self, payload: &[u8]) -> Result<Vec<u8>> {
        if payload.len() < MAGIC.len() + NONCE_LEN + 16 {
            return Err(CoreError::Crypto(
                "зашифрованный файл слишком короткий".into(),
            ));
        }
        if &payload[..MAGIC.len()] != MAGIC {
            return Err(CoreError::Crypto(
                "неизвестный формат зашифрованного файла".into(),
            ));
        }
        let nonce_start = MAGIC.len();
        let nonce_end = nonce_start + NONCE_LEN;
        let nonce_bytes: [u8; NONCE_LEN] = payload[nonce_start..nonce_end]
            .try_into()
            .map_err(|_| CoreError::Crypto("некорректный nonce".into()))?;
        let nonce: Nonce<aes_gcm::aead::consts::U12> = Nonce::from(nonce_bytes);
        self.cipher
            .decrypt(&nonce, &payload[nonce_end..])
            .map_err(|e| CoreError::Crypto(format!("ошибка расшифровки: {e}")))
    }
}

/// Passwords are written to the platform keyring and to an encrypted local
/// fallback. The fallback keeps the application usable when Secret Service is
/// unavailable (headless sessions, minimal window managers, Flatpak quirks).
#[derive(Debug, Clone)]
pub struct SecretStore {
    service: String,
    fallback_path: PathBuf,
    cipher: LocalCipher,
}

impl SecretStore {
    pub fn new(service: &str, data_dir: &Path) -> Result<Self> {
        Ok(Self {
            service: service.to_owned(),
            fallback_path: data_dir.join("secrets.enc"),
            cipher: LocalCipher::new(data_dir)?,
        })
    }

    pub fn get(&self, key: &str) -> Option<String> {
        if let Ok(entry) = keyring::Entry::new(&self.service, key) {
            if let Ok(value) = entry.get_password() {
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
        self.load_fallback().get(key).cloned()
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        let mut fallback = self.load_fallback();
        if value.is_empty() {
            fallback.remove(key);
        } else {
            fallback.insert(key.to_owned(), value.to_owned());
        }
        self.save_fallback(&fallback)?;

        if let Ok(entry) = keyring::Entry::new(&self.service, key) {
            let result = if value.is_empty() {
                entry.delete_credential()
            } else {
                entry.set_password(value)
            };
            if let Err(error) = result {
                debug!(key, %error, "keyring unavailable; using encrypted fallback");
            }
        }
        Ok(())
    }

    pub fn delete(&self, key: &str) -> Result<()> {
        self.set(key, "")
    }

    fn load_fallback(&self) -> BTreeMap<String, String> {
        let Ok(Some(payload)) = read_optional(&self.fallback_path) else {
            return BTreeMap::new();
        };
        match self.cipher.decrypt(&payload) {
            Ok(plain) => serde_json::from_slice(&plain).unwrap_or_else(|error| {
                warn!(%error, "could not parse encrypted secret store");
                BTreeMap::new()
            }),
            Err(error) => {
                warn!(%error, "could not decrypt secret store");
                BTreeMap::new()
            }
        }
    }

    fn save_fallback(&self, map: &BTreeMap<String, String>) -> Result<()> {
        let plain = serde_json::to_vec(map)?;
        let payload = self.cipher.encrypt(&plain)?;
        atomic_write(&self.fallback_path, &payload)
    }

    pub fn encrypt_bytes(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        self.cipher.encrypt(bytes)
    }

    pub fn decrypt_bytes(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        self.cipher.decrypt(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cipher_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let cipher = LocalCipher::new(dir.path()).unwrap();
        let encrypted = cipher.encrypt(b"hello, rutracker").unwrap();
        assert_ne!(&encrypted[4..], b"hello, rutracker");
        let decrypted = cipher.decrypt(&encrypted).unwrap();
        assert_eq!(decrypted, b"hello, rutracker");
    }

    #[test]
    fn cipher_rejects_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let cipher = LocalCipher::new(dir.path()).unwrap();
        let mut encrypted = cipher.encrypt(b"secret").unwrap();
        let last = encrypted.len() - 1;
        encrypted[last] ^= 0x01;
        assert!(cipher.decrypt(&encrypted).is_err());
    }

    #[test]
    fn encrypted_fallback_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let store = SecretStore::new("rutracker-desktop-test", dir.path()).unwrap();
        store.set("proxy-password", "hunter2").unwrap();
        assert_eq!(store.get("proxy-password").as_deref(), Some("hunter2"));
        store.delete("proxy-password").unwrap();
        assert_eq!(store.get("proxy-password"), None);
    }
}
