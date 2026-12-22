//! Google Drive istemcisi (ADR 0028). Kurallar ve yanıt doğrulama
//! `domain::gdrive`te; burada ağ (libsoup), tarayıcı ve yerel dönüş adresi.
//!
//! Giriş: sistem tarayıcısında Google'ın kendi sayfası açılır (parola
//! uygulamaya hiç gelmez). Dönüş yalnızca `127.0.0.1` üzerinde, rastgele bir
//! kapıda dinlenir; PKCE ve `state` ile başka bir uygulamanın araya girmesi
//! önlenir. Yenileme belirteci kasada durur; erişim belirteci yalnızca
//! bellekte.
//!
//! Dosyalar Drive'ın uygulama alanındadır (`appDataFolder`): kullanıcının
//! Drive'ında görünmez, uygulama da kullanıcının öbür dosyalarını göremez.
//! İçerik zaten şifrelidir (eşitleme anahtarı ya da kasa anahtarı).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use domain::Secret;
use domain::gdrive::{self, Callback, DriveFile};
use gtk::gio::prelude::*;
use gtk::{gio, glib};
use soup::prelude::*;

const CLIENT_ID: Option<&str> = option_env!("SSHALPEREN_GOOGLE_CLIENT_ID");
const CLIENT_SECRET: Option<&str> = option_env!("SSHALPEREN_GOOGLE_CLIENT_SECRET");
/// Tarayıcıda izin vermek için süre.
const SIGN_IN_LIMIT: Duration = Duration::from_secs(10 * 60);
/// Erişim belirteci bitmeden bu kadar önce yenilenir.
const TOKEN_MARGIN: Duration = Duration::from_secs(120);

/// Oturum sona erdi: yeniden giriş gerekir.
pub const EXPIRED: &str = "Google oturumu sona erdi; Tercihler › Eşitleme'den yeniden giriş yap";

type Result<T> = std::result::Result<T, String>;

/// Bu derlemede Google girişi var mı (istemci kimliği gömülü mü)?
pub fn is_available() -> bool {
    client().is_some()
}

fn client() -> Option<(&'static str, &'static str)> {
    Some((CLIENT_ID?, CLIENT_SECRET?))
}

fn session() -> soup::Session {
    let session = soup::Session::new();
    session.set_user_agent(&format!("sshAlperen/{}", super::updates::CURRENT));
    session.set_timeout(60);
    session
}

fn random_text(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| e.to_string())?;
    Ok(gdrive::base64url(&buf))
}

/// Girişin sonucu.
#[derive(Debug)]
pub struct SignedIn {
    /// Kasada saklanacak yenileme belirteci.
    pub refresh: Secret,
    /// Hesabın e-posta adresi (bilinmiyorsa "Google hesabı").
    pub account: String,
    pub drive: Drive,
}

/// Tarayıcıda Google girişini açar ve izni bekler. `cancel` iptal edilirse
/// (kullanıcı vazgeçti) dinleme kapanır.
pub async fn sign_in(cancel: &gio::Cancellable) -> Result<SignedIn> {
    let (client_id, client_secret) = client().ok_or("Bu derlemede Google girişi yok")?;
    let listener = gio::SocketListener::new();
    let loopback = gio::InetAddress::new_loopback(gio::SocketFamily::Ipv4);
    let bound = listener
        .add_address(
            &gio::InetSocketAddress::new(&loopback, 0),
            gio::SocketType::Stream,
            gio::SocketProtocol::Tcp,
            None::<&glib::Object>,
        )
        .map_err(|e| format!("Giriş başlatılamadı: {e}"))?;
    let port = bound
        .downcast_ref::<gio::InetSocketAddress>()
        .map(|a| a.port())
        .ok_or("Giriş başlatılamadı")?;
    let redirect = format!("http://127.0.0.1:{port}");
    let verifier = random_text(48)?;
    let state = random_text(24)?;
    let mut sha = glib::Checksum::new(glib::ChecksumType::Sha256).ok_or("SHA-256 yok")?;
    sha.update(verifier.as_bytes());
    let challenge = gdrive::base64url(&sha.digest());
    let url = gdrive::auth_url(client_id, &redirect, &challenge, &state);

    let closer = listener.clone();
    let handler = cancel.connect_cancelled_local(move |_| closer.close());
    gio::AppInfo::launch_default_for_uri_future(&url, None::<&gio::AppLaunchContext>)
        .await
        .map_err(|e| format!("Tarayıcı açılamadı: {e}"))?;
    let code = glib::future_with_timeout(SIGN_IN_LIMIT, wait_for_code(&listener, &state)).await;
    if let Some(handler) = handler {
        cancel.disconnect_cancelled(handler);
    }
    listener.close();
    let code = code.map_err(|_| "Giriş zaman aşımına uğradı".to_string())??;

    let body = gdrive::form(&[
        ("code", &code),
        ("client_id", client_id),
        ("client_secret", client_secret),
        ("redirect_uri", &redirect),
        ("grant_type", "authorization_code"),
        ("code_verifier", &verifier),
    ]);
    let session = session();
    let (status, bytes) = post_form(&session, gdrive::TOKEN_URL, body).await?;
    if status != 200 {
        tracing::info!("google belirteç alınamadı: {status}");
        return Err("Google girişi tamamlanamadı; yeniden dene".into());
    }
    let token = gdrive::parse_token(&bytes).ok_or("Google'ın yanıtı okunamadı")?;
    let refresh = token
        .refresh
        .clone()
        .ok_or("Google kalıcı oturum vermedi; yeniden dene")?;
    let drive = Drive::with_session(session, refresh.clone());
    drive.keep_access(token.access, token.expires_in);
    let account = match drive.account().await {
        Ok(a) => a,
        Err(e) => {
            tracing::info!("google hesap adı alınamadı: {e}");
            "Google hesabı".into()
        }
    };
    Ok(SignedIn {
        refresh,
        account,
        drive,
    })
}

/// Tarayıcının dönüşünü bekler; ilgisiz istekler (ör. `/favicon.ico`) yanıtlanıp
/// geçilir.
async fn wait_for_code(listener: &gio::SocketListener, state: &str) -> Result<String> {
    loop {
        let (connection, _) = listener
            .accept_future()
            .await
            .map_err(|_| "Giriş yarıda kaldı".to_string())?;
        let line = read_request_line(&connection).await;
        let (page, result) = match gdrive::parse_callback(&line) {
            Callback::Code { code, state: got } if got == state => (PAGE_OK, Some(Ok(code))),
            Callback::Denied { error, state: got } if got == state => {
                tracing::info!("google girişi reddedildi: {error}");
                (
                    PAGE_DENIED,
                    Some(Err("Google girişinde izin verilmedi".to_string())),
                )
            }
            // Bu girişe ait olmayan istek: yok sayılır, beklemeye devam.
            Callback::Code { .. } | Callback::Denied { .. } | Callback::Other => (PAGE_OTHER, None),
        };
        respond(&connection, page).await;
        if let Some(result) = result {
            return result;
        }
    }
}

async fn read_request_line(connection: &gio::SocketConnection) -> String {
    let input = connection.input_stream();
    let mut got = Vec::new();
    while got.len() < 8192 {
        let Ok((buf, n)) = input
            .read_future(vec![0u8; 4096], glib::Priority::DEFAULT)
            .await
        else {
            break;
        };
        if n == 0 {
            break;
        }
        got.extend_from_slice(&buf[..n]);
        if got.windows(2).any(|w| w == b"\r\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(&got);
    text.lines().next().unwrap_or_default().to_string()
}

const PAGE_OK: &str = "Giriş tamam. sshAlperen'e dönebilirsin; bu sekmeyi kapatabilirsin.";
const PAGE_DENIED: &str = "İzin verilmedi. sshAlperen'e dönüp yeniden deneyebilirsin.";
const PAGE_OTHER: &str = "sshAlperen";

async fn respond(connection: &gio::SocketConnection, message: &str) {
    let html = format!(
        "<!doctype html><html lang=\"tr\"><meta charset=\"utf-8\"><title>sshAlperen</title>\
         <body style=\"font-family:sans-serif;display:grid;place-items:center;height:90vh;\
         color:#1f2a27\"><p style=\"font-size:18px\">{message}</p></body></html>"
    );
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    let output = connection.output_stream();
    let _ = output
        .write_all_future(reply.into_bytes(), glib::Priority::DEFAULT)
        .await;
    let _ = connection.close_future(glib::Priority::DEFAULT).await;
}

async fn post_form(session: &soup::Session, url: &str, body: String) -> Result<(u32, Vec<u8>)> {
    let message = soup::Message::new("POST", url).map_err(|e| e.to_string())?;
    message.set_request_body_from_bytes(
        Some("application/x-www-form-urlencoded"),
        Some(&glib::Bytes::from_owned(body.into_bytes())),
    );
    send(session, &message, gdrive::MAX_JSON).await
}

async fn send(
    session: &soup::Session,
    message: &soup::Message,
    limit: usize,
) -> Result<(u32, Vec<u8>)> {
    let bytes = session
        .send_and_read_future(message, glib::Priority::DEFAULT)
        .await
        .map_err(|e| {
            tracing::info!("google drive isteği olmadı: {e}");
            "Google Drive'a bağlanılamadı (internet bağlantısı?)".to_string()
        })?;
    if bytes.len() > limit {
        return Err("Google Drive'dan beklenenden büyük yanıt geldi".into());
    }
    Ok((message.status_code(), bytes.to_vec()))
}

/// Drive'ın uygulama alanı. Klonlar aynı oturumu paylaşır.
#[derive(Clone)]
pub struct Drive(Rc<Inner>);

struct Inner {
    session: soup::Session,
    refresh: Secret,
    access: RefCell<Option<(Secret, Instant)>>,
    /// İndirilen dosyalar (kimlik → değişiklik anı, içerik): değişmeyen paket
    /// her turda yeniden indirilmez.
    cache: RefCell<HashMap<String, (String, Vec<u8>)>>,
}

impl std::fmt::Debug for Drive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Drive(***)")
    }
}

impl Drive {
    pub fn new(refresh: Secret) -> Self {
        Self::with_session(session(), refresh)
    }

    fn with_session(session: soup::Session, refresh: Secret) -> Self {
        Self(Rc::new(Inner {
            session,
            refresh,
            access: RefCell::new(None),
            cache: RefCell::new(HashMap::new()),
        }))
    }

    fn keep_access(&self, access: Secret, expires_in: u64) {
        let until = Instant::now() + Duration::from_secs(expires_in);
        self.0.access.replace(Some((access, until)));
    }

    /// Geçerli erişim belirteci; gerekirse yenilenir.
    async fn access(&self) -> Result<Secret> {
        if let Some((token, until)) = self.0.access.borrow().as_ref()
            && Instant::now() + TOKEN_MARGIN < *until
        {
            return Ok(token.clone());
        }
        let (client_id, client_secret) = client().ok_or("Bu derlemede Google girişi yok")?;
        let body = gdrive::form(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("refresh_token", self.0.refresh.expose()),
            ("grant_type", "refresh_token"),
        ]);
        let (status, bytes) = post_form(&self.0.session, gdrive::TOKEN_URL, body).await?;
        if status != 200 {
            if gdrive::is_expired_grant(&bytes) {
                return Err(EXPIRED.into());
            }
            tracing::info!("google belirteci yenilenemedi: {status}");
            return Err(format!("Google oturumu yenilenemedi ({status})"));
        }
        let token = gdrive::parse_token(&bytes).ok_or("Google'ın yanıtı okunamadı")?;
        self.keep_access(token.access.clone(), token.expires_in);
        Ok(token.access)
    }

    /// Yetkili istek; erişim belirteci reddedilirse bir kez yenileyip yineler.
    async fn call(
        &self,
        method: &str,
        url: &str,
        body: Option<(&str, Vec<u8>)>,
        limit: usize,
    ) -> Result<Vec<u8>> {
        for attempt in 0..2 {
            let token = self.access().await?;
            let message = soup::Message::new(method, url).map_err(|e| e.to_string())?;
            if let Some(headers) = message.request_headers() {
                headers.append("Authorization", &format!("Bearer {}", token.expose()));
            }
            if let Some((kind, bytes)) = &body {
                message.set_request_body_from_bytes(
                    Some(kind),
                    Some(&glib::Bytes::from_owned(bytes.clone())),
                );
            }
            let (status, bytes) = send(&self.0.session, &message, limit).await?;
            match status {
                200..=299 => return Ok(bytes),
                401 if attempt == 0 => {
                    self.0.access.replace(None);
                }
                401 => return Err(EXPIRED.into()),
                403 | 429 => {
                    tracing::info!("google drive reddetti: {status}");
                    return Err(
                        "Google Drive şu an isteği kabul etmiyor; biraz sonra yeniden dener".into(),
                    );
                }
                507 => return Err("Google Drive'da yer kalmadı".into()),
                n => {
                    tracing::info!("google drive {n} döndü");
                    return Err(format!("Google Drive {n} döndü"));
                }
            }
        }
        Err(EXPIRED.into())
    }

    /// Hesabın e-posta adresi.
    pub async fn account(&self) -> Result<String> {
        let bytes = self
            .call("GET", gdrive::ABOUT_URL, None, gdrive::MAX_JSON)
            .await?;
        gdrive::parse_about(&bytes).ok_or_else(|| "Hesap adı okunamadı".into())
    }

    /// Uygulama alanındaki dosyalar.
    pub async fn list(&self) -> Result<Vec<DriveFile>> {
        let mut files = Vec::new();
        let mut page: Option<String> = None;
        loop {
            let url = gdrive::list_url(page.as_deref());
            let bytes = self.call("GET", &url, None, gdrive::MAX_JSON).await?;
            let (mut got, next) =
                gdrive::parse_list(&bytes).ok_or("Google Drive listesi okunamadı")?;
            files.append(&mut got);
            match next {
                Some(next) if files.len() < 10_000 => page = Some(next),
                _ => break,
            }
        }
        Ok(files)
    }

    /// Adı verilen dosyalar (Drive aynı adla birden çok dosyaya izin verir).
    pub async fn find(&self, name: &str) -> Result<Vec<DriveFile>> {
        Ok(self
            .list()
            .await?
            .into_iter()
            .filter(|f| f.name == name)
            .collect())
    }

    /// Dosyanın içeriği (değişmediyse önbellekten).
    pub async fn download(&self, file: &DriveFile) -> Result<Vec<u8>> {
        if let Some((modified, bytes)) = self.0.cache.borrow().get(&file.id)
            && *modified == file.modified
            && !modified.is_empty()
        {
            return Ok(bytes.clone());
        }
        let url = format!("{}/{}?alt=media", gdrive::FILES_URL, file.id);
        let bytes = self.call("GET", &url, None, gdrive::MAX_FILE).await?;
        self.0
            .cache
            .borrow_mut()
            .insert(file.id.clone(), (file.modified.clone(), bytes.clone()));
        Ok(bytes)
    }

    /// Dosyayı yazar: aynı adla varsa üzerine (fazlası silinir), yoksa yeni.
    pub async fn put(&self, name: &str, bytes: Vec<u8>) -> Result<()> {
        let mut existing = self.find(name).await?;
        match existing.pop() {
            Some(file) => {
                let url = format!("{}/{}?uploadType=media", gdrive::UPLOAD_URL, file.id);
                self.call(
                    "PATCH",
                    &url,
                    Some(("application/octet-stream", bytes)),
                    gdrive::MAX_JSON,
                )
                .await?;
                for extra in existing {
                    let _ = self.delete(&extra).await;
                }
            }
            None => {
                let boundary = format!("sshalperen-{}", random_text(18)?);
                let body = gdrive::multipart(&boundary, name, &bytes);
                let url = format!("{}?uploadType=multipart", gdrive::UPLOAD_URL);
                let kind = format!("multipart/related; boundary={boundary}");
                self.call("POST", &url, Some((&kind, body)), gdrive::MAX_JSON)
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn delete(&self, file: &DriveFile) -> Result<()> {
        let url = format!("{}/{}", gdrive::FILES_URL, file.id);
        match self.call("DELETE", &url, None, gdrive::MAX_JSON).await {
            // Zaten silinmiş.
            Err(e) if e.contains(" 404 ") || e.ends_with(" 404 döndü") => Ok(()),
            other => other.map(|_| ()),
        }?;
        self.0.cache.borrow_mut().remove(&file.id);
        Ok(())
    }

    /// Oturumu Google tarafında da kapatır (eşitleme kapatılınca; olmazsa
    /// zararı yok, belirteç zaten silinir).
    pub async fn revoke(&self) {
        let body = gdrive::form(&[("token", self.0.refresh.expose())]);
        if let Err(e) = post_form(&self.0.session, gdrive::REVOKE_URL, body).await {
            tracing::info!("google oturumu kapatılamadı: {e}");
        }
    }
}
