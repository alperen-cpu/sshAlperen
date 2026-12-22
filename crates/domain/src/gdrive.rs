//! Google Drive ile eşitleme (ADR 0028): ağa çıkmayan kurallar. İstek
//! adresleri ve gövdeleri burada kurulur, Google'dan gelen yanıtlar burada
//! doğrulanır; ağ ve tarayıcı işleri `app::model::gdrive`te.
//!
//! Uygulama yalnızca `drive.appdata` iznini ister: Drive'ın kullanıcıya
//! görünmeyen, yalnızca bu uygulamanın erişebildiği alanı. Kullanıcının öbür
//! dosyalarını göremez.

use serde::Deserialize;

use crate::Secret;

pub const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
pub const FILES_URL: &str = "https://www.googleapis.com/drive/v3/files";
pub const UPLOAD_URL: &str = "https://www.googleapis.com/upload/drive/v3/files";
pub const ABOUT_URL: &str = "https://www.googleapis.com/drive/v3/about?fields=user(emailAddress)";
pub const SCOPE: &str = "https://www.googleapis.com/auth/drive.appdata";
/// Yanıtlar için üst sınır (liste ve belirteç yanıtları küçüktür).
pub const MAX_JSON: usize = 4 * 1024 * 1024;
/// Uygulama alanındaki bir dosya için üst sınır.
pub const MAX_FILE: usize = 64 * 1024 * 1024;
/// Dosya adı için üst sınır (bizim adlarımız kısadır).
const MAX_NAME: usize = 200;

/// Giriş adresi (PKCE, yerel dönüş adresi). `challenge`: doğrulayıcının
/// SHA-256 özetinin base64url hâli.
pub fn auth_url(client_id: &str, redirect: &str, challenge: &str, state: &str) -> String {
    format!(
        "{AUTH_URL}?{}",
        form(&[
            ("client_id", client_id),
            ("redirect_uri", redirect),
            ("response_type", "code"),
            ("scope", SCOPE),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256"),
            ("state", state),
            // Yenileme belirteci her girişte gelsin.
            ("access_type", "offline"),
            ("prompt", "consent select_account"),
        ])
    )
}

/// `application/x-www-form-urlencoded` gövde ya da sorgu.
pub fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = s.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// base64url, dolgusuz (PKCE doğrulayıcısı ve özeti için).
pub fn base64url(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            out.push(char::from(ABC[((n >> (18 - 6 * i)) & 63) as usize]));
        }
    }
    out
}

/// Tarayıcının yerel dönüş adresine yaptığı istek.
#[derive(Debug, PartialEq, Eq)]
pub enum Callback {
    /// İzin verildi.
    Code { code: String, state: String },
    /// Kullanıcı vazgeçti ya da Google hata döndü. `state` de denetlenir:
    /// başka bir yerel program sahte "reddedildi" ile girişi bozamasın.
    Denied { error: String, state: String },
    /// Bizimle ilgisiz istek (ör. `/favicon.ico`).
    Other,
}

/// HTTP isteğinin ilk satırı: `GET /?code=…&state=… HTTP/1.1`.
pub fn parse_callback(request_line: &str) -> Callback {
    let mut parts = request_line.split(' ');
    let (Some("GET"), Some(target)) = (parts.next(), parts.next()) else {
        return Callback::Other;
    };
    let Some(query) = target.strip_prefix("/?") else {
        return Callback::Other;
    };
    let mut code = None;
    let mut state = None;
    let mut error = None;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = decode(v).filter(|v| v.len() <= 2048 && !v.chars().any(char::is_control));
        match k {
            "code" => code = v,
            "state" => state = v,
            "error" => error = v.or(Some("bilinmeyen hata".into())),
            _ => {}
        }
    }
    match (code, state, error) {
        (_, Some(state), Some(error)) => Callback::Denied { error, state },
        (_, None, Some(_)) => Callback::Other,
        (Some(code), Some(state), None) if !code.is_empty() => Callback::Code { code, state },
        _ => Callback::Other,
    }
}

/// Belirteç yanıtı.
#[derive(Debug)]
pub struct Token {
    pub access: Secret,
    /// Geçerlilik süresi (saniye).
    pub expires_in: u64,
    /// Yalnızca girişte gelir; yenilemede gelmeyebilir.
    pub refresh: Option<Secret>,
}

#[derive(Deserialize)]
struct RawToken {
    access_token: String,
    #[serde(default)]
    expires_in: u64,
    #[serde(default)]
    refresh_token: Option<String>,
}

pub fn parse_token(bytes: &[u8]) -> Option<Token> {
    if bytes.len() > MAX_JSON {
        return None;
    }
    let raw: RawToken = serde_json::from_slice(bytes).ok()?;
    let ok = |t: &str| !t.is_empty() && t.len() <= 4096 && t.bytes().all(|b| b.is_ascii_graphic());
    if !ok(&raw.access_token) || raw.refresh_token.as_deref().is_some_and(|t| !ok(t)) {
        return None;
    }
    Some(Token {
        access: Secret::new(raw.access_token),
        expires_in: raw.expires_in.clamp(60, 24 * 60 * 60),
        refresh: raw.refresh_token.map(Secret::new),
    })
}

#[derive(Deserialize)]
struct RawError {
    #[serde(default)]
    error: String,
}

/// Belirteç hatası `invalid_grant` ise oturum sona ermiştir (izin geri
/// alındı, parola değişti ya da uzun süre kullanılmadı): yeniden giriş gerekir.
pub fn is_expired_grant(bytes: &[u8]) -> bool {
    serde_json::from_slice::<RawError>(bytes).is_ok_and(|e| e.error == "invalid_grant")
}

/// Uygulama alanındaki bir dosya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveFile {
    pub id: String,
    pub name: String,
    /// Son değişiklik (RFC 3339; yalnızca karşılaştırmak için).
    pub modified: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawList {
    #[serde(default)]
    files: Vec<RawFile>,
    #[serde(default)]
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawFile {
    id: String,
    name: String,
    #[serde(default)]
    modified_time: String,
}

/// Dosya kimliği yalnızca harf, rakam, `-` ve `_` olabilir (adreste kullanılır).
pub fn is_file_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME && !name.chars().any(|c| c.is_control() || c == '/')
}

/// Liste sayfası ve sonraki sayfanın belirteci. Geçersiz kayıtlar atlanır.
pub fn parse_list(bytes: &[u8]) -> Option<(Vec<DriveFile>, Option<String>)> {
    if bytes.len() > MAX_JSON {
        return None;
    }
    let raw: RawList = serde_json::from_slice(bytes).ok()?;
    let files = raw
        .files
        .into_iter()
        .filter(|f| is_file_id(&f.id) && is_name(&f.name) && f.modified_time.len() <= 64)
        .map(|f| DriveFile {
            id: f.id,
            name: f.name,
            modified: f.modified_time,
        })
        .collect();
    let next = raw
        .next_page_token
        .filter(|t| t.len() <= 1024 && t.bytes().all(|b| b.is_ascii_graphic()));
    Some((files, next))
}

/// Uygulama alanındaki dosyaların listesi adresi.
pub fn list_url(page: Option<&str>) -> String {
    let mut pairs = vec![
        ("spaces", "appDataFolder"),
        ("fields", "nextPageToken,files(id,name,modifiedTime)"),
        ("pageSize", "1000"),
    ];
    if let Some(page) = page {
        pairs.push(("pageToken", page));
    }
    format!("{FILES_URL}?{}", form(&pairs))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAbout {
    user: RawUser,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawUser {
    #[serde(default)]
    email_address: String,
}

/// Hesabın e-posta adresi (Tercihler'de gösterilir).
pub fn parse_about(bytes: &[u8]) -> Option<String> {
    if bytes.len() > MAX_JSON {
        return None;
    }
    let about: RawAbout = serde_json::from_slice(bytes).ok()?;
    let email = about.user.email_address;
    is_account(&email).then_some(email)
}

/// Ayarlarda saklanan hesap adı.
pub fn is_account(account: &str) -> bool {
    !account.is_empty() && account.len() <= 320 && !account.chars().any(char::is_control)
}

/// Yeni dosya yükleme gövdesi (`multipart/related`): üst bilgi ve içerik.
pub fn multipart(boundary: &str, name: &str, content: &[u8]) -> Vec<u8> {
    let meta = serde_json::json!({ "name": name, "parents": ["appDataFolder"] });
    let mut out = Vec::with_capacity(content.len() + 512);
    out.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n\
             --{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    out.extend_from_slice(content);
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_matches_rfc4648() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(b"foob"), "Zm9vYg");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn auth_url_is_encoded() {
        let url = auth_url("id.apps", "http://127.0.0.1:5000", "abc", "st");
        assert!(url.starts_with(AUTH_URL));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A5000"));
        assert!(url.contains("scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.appdata"));
        assert!(url.contains("code_challenge_method=S256"));
    }

    #[test]
    fn callback_is_parsed() {
        assert_eq!(
            parse_callback("GET /?state=s1&code=4%2F0Ab HTTP/1.1"),
            Callback::Code {
                code: "4/0Ab".into(),
                state: "s1".into()
            }
        );
        assert_eq!(
            parse_callback("GET /?error=access_denied&state=s1 HTTP/1.1"),
            Callback::Denied {
                error: "access_denied".into(),
                state: "s1".into()
            }
        );
        assert_eq!(
            parse_callback("GET /?error=access_denied HTTP/1.1"),
            Callback::Other
        );
        assert_eq!(parse_callback("GET /favicon.ico HTTP/1.1"), Callback::Other);
        assert_eq!(
            parse_callback("POST /?code=a&state=b HTTP/1.1"),
            Callback::Other
        );
        assert_eq!(
            parse_callback("GET /?code=a%0Ab&state=b HTTP/1.1"),
            Callback::Other
        );
    }

    #[test]
    fn token_is_validated() {
        let t =
            parse_token(br#"{"access_token":"ya29.x","expires_in":3599,"refresh_token":"1//r"}"#)
                .unwrap();
        assert_eq!(t.access.expose(), "ya29.x");
        assert_eq!(t.expires_in, 3599);
        assert_eq!(t.refresh.unwrap().expose(), "1//r");
        assert!(parse_token(br#"{"access_token":"a b"}"#).is_none());
        assert!(parse_token(b"{}").is_none());
        assert!(is_expired_grant(br#"{"error":"invalid_grant"}"#));
        assert!(!is_expired_grant(br#"{"error":"invalid_client"}"#));
    }

    #[test]
    fn list_drops_bad_entries() {
        let json = br#"{"nextPageToken":"p2","files":[
            {"id":"abc_1","name":"sshalperen-0a.sync","modifiedTime":"2026-12-22T10:00:00Z"},
            {"id":"../x","name":"bad","modifiedTime":""},
            {"id":"def","name":"a/b","modifiedTime":""}]}"#;
        let (files, next) = parse_list(json).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].id, "abc_1");
        assert_eq!(next.as_deref(), Some("p2"));
    }

    #[test]
    fn about_and_multipart() {
        assert_eq!(
            parse_about(br#"{"user":{"emailAddress":"a@b.c"}}"#).as_deref(),
            Some("a@b.c")
        );
        let body = multipart("B", "x\"y", b"DATA");
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with("--B\r\n"));
        assert!(text.contains(r#""name":"x\"y""#));
        assert!(text.contains("appDataFolder"));
        assert!(text.ends_with("DATA\r\n--B--\r\n"));
    }
}
