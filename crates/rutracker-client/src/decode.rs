use encoding_rs::{Encoding, UTF_8, WINDOWS_1251};
use percent_encoding::{percent_encode, NON_ALPHANUMERIC};

#[derive(Debug, Clone)]
pub struct DecodedPage {
    pub text: String,
    pub encoding: &'static str,
    pub had_errors: bool,
}

/// Decode a RuTracker page.
///
/// RuTracker serves windows-1251, but the site is also mirrored and proxied, so
/// the encoding is resolved from the HTTP header, a BOM, `<meta charset>`, and
/// finally the supplied fallback. Windows-1251 is the default for tracker
/// pages because that is what the real site uses.
pub fn decode_page(
    bytes: &[u8],
    content_type: Option<&str>,
    fallback: &'static Encoding,
) -> DecodedPage {
    let encoding = detect_encoding(bytes, content_type).unwrap_or(fallback);
    let (text, actual, had_errors) = encoding.decode(bytes);
    DecodedPage {
        text: text.into_owned(),
        encoding: actual.name(),
        had_errors,
    }
}

pub fn decode_cp1251(bytes: &[u8]) -> DecodedPage {
    decode_page(bytes, None, WINDOWS_1251)
}

fn detect_encoding(bytes: &[u8], content_type: Option<&str>) -> Option<&'static Encoding> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Some(UTF_8);
    }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return None;
    }

    if let Some(content_type) = content_type {
        if let Some(label) = charset_from_header(content_type) {
            if let Some(encoding) = Encoding::for_label(label.as_bytes()) {
                return Some(encoding);
            }
        }
    }

    charset_from_meta(&bytes[..bytes.len().min(8192)])
        .and_then(|label| Encoding::for_label(label.as_bytes()))
}

fn charset_from_header(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let index = lower.find("charset=")?;
    let rest = &value[index + "charset=".len()..];
    let value = rest
        .trim_start()
        .trim_matches('"')
        .split([';', ' ', '"'])
        .next()?
        .trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}

fn charset_from_meta(bytes: &[u8]) -> Option<String> {
    let ascii: Vec<u8> = bytes
        .iter()
        .map(|b| {
            if b.is_ascii() {
                b.to_ascii_lowercase()
            } else {
                b' '
            }
        })
        .collect();
    let haystack = String::from_utf8_lossy(&ascii);

    for marker in ["charset=", "charset =", "charset:\""] {
        let mut offset = 0;
        while let Some(found) = haystack[offset..].find(marker) {
            let start = offset + found + marker.len();
            let rest = &haystack[start..];
            let value: String = rest
                .trim_start()
                .trim_start_matches('"')
                .trim_start_matches('\'')
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .collect();
            if !value.is_empty() {
                return Some(value);
            }
            offset = start;
        }
    }
    None
}

/// RuTracker's HTML forms are submitted in the document encoding. Percent
/// encoding UTF-8 would corrupt Russian search queries and the login button, so
/// form bodies are built from windows-1251 bytes explicitly.
pub fn encode_cp1251_form(fields: &[(String, String)]) -> String {
    fields
        .iter()
        .map(|(key, value)| {
            let key = encode_component(key);
            let value = encode_component(value);
            format!("{key}={value}")
        })
        .collect::<Vec<_>>()
        .join("&")
}

fn encode_component(value: &str) -> String {
    let (bytes, _, _) = WINDOWS_1251.encode(value);
    percent_encode(bytes.as_ref(), NON_ALPHANUMERIC).to_string()
}

pub fn encode_cp1251_query(fields: &[(String, String)]) -> String {
    encode_cp1251_form(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_cp1251() {
        let bytes = [0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2]; // Привет
        let page = decode_cp1251(&bytes);
        assert_eq!(page.text, "Привет");
        assert_eq!(page.encoding, "windows-1251");
    }

    #[test]
    fn respects_meta_charset() {
        let html = "<html><head><meta charset=\"windows-1251\"></head><body>Тест</body></html>";
        let (bytes, _, _) = WINDOWS_1251.encode(html);
        let page = decode_page(bytes.as_ref(), Some("text/html"), UTF_8);
        assert!(page.text.contains("Тест"));
        assert_eq!(page.encoding, "windows-1251");
    }

    #[test]
    fn utf8_bom_wins() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("Привет".as_bytes());
        let page = decode_page(
            &bytes,
            Some("text/html; charset=windows-1251"),
            WINDOWS_1251,
        );
        assert_eq!(page.text, "Привет");
        assert_eq!(page.encoding, "UTF-8");
    }

    #[test]
    fn encodes_form_in_cp1251() {
        let body = encode_cp1251_form(&[("nm".into(), "Металлика".into())]);
        assert_eq!(body, "nm=%CC%E5%F2%E0%EB%EB%E8%EA%E0");
    }
}
