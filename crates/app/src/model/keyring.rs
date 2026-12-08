//! Kasa ana parolasının GNOME Anahtarlığı'nda (Secret Service) hatırlanması
//! (ADR 0010). Kullanıcı isterse ana parola, oturum açınca kilidi açılan
//! anahtarlığa konur; uygulama açılınca oradan okunup kasa sorulmadan açılır.
//!
//! - Kayıt kasa dosyasına bağlıdır (`vault` özniteliği = dosyanın yolu) ve
//!   uygulama kimliğiyle ayrılır (geliştirme sürümü ayrı kayıt tutar).
//! - Parola günlüğe yazılmaz; anahtarlıktan okunan bayt dizisi `Secret`e
//!   çevrilince silinir.
//! - Anahtarlık yoksa ya da cevap vermezse hata yutulur: kasa her zamanki
//!   gibi sorulur.

use std::path::Path;
use std::time::Duration;

use domain::Secret;
use gtk::glib;

/// Anahtarlık bu sürede cevap vermezse vazgeçilir (ör. servis takıldı).
const TIMEOUT: Duration = Duration::from_secs(8);
const LABEL: &str = "sshAlperen kasa ana parolası";
const PURPOSE: &str = "vault-master-password";

fn attributes(vault: &Path) -> [(&'static str, String); 3] {
    [
        ("application", crate::APP_ID.to_string()),
        ("purpose", PURPOSE.to_string()),
        ("vault", vault.to_string_lossy().into_owned()),
    ]
}

async fn keyring() -> Result<oo7::Keyring, String> {
    let keyring = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
    // Oturum anahtarlığı normalde açıktır; kilitliyse sistem kendi
    // penceresinde sorar.
    if keyring.is_locked().await.unwrap_or(false) {
        keyring.unlock().await.map_err(|e| e.to_string())?;
    }
    Ok(keyring)
}

async fn with_timeout<T>(
    f: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    glib::future_with_timeout(TIMEOUT, f)
        .await
        .map_err(|_| "GNOME Anahtarlığı cevap vermedi".to_string())?
}

/// Hatırlanan ana parola (yoksa ya da anahtarlık kullanılamıyorsa `None`).
pub async fn load(vault: &Path) -> Option<Secret> {
    let attrs = attributes(vault);
    let result = with_timeout(async {
        let keyring = keyring().await?;
        let items = keyring
            .search_items(&attrs)
            .await
            .map_err(|e| e.to_string())?;
        let Some(item) = items.first() else {
            return Ok(None);
        };
        let secret = item.secret().await.map_err(|e| e.to_string())?;
        Ok(secret.as_str().map(Secret::new))
    })
    .await;
    match result {
        Ok(found) => found,
        Err(e) => {
            tracing::debug!("anahtarlık okunamadı: {e}");
            None
        }
    }
}

/// Ana parolayı hatırlar (varsa eskisinin yerine).
pub async fn save(vault: &Path, password: &Secret) -> Result<(), String> {
    let attrs = attributes(vault);
    let secret = oo7::Secret::text(password.expose());
    with_timeout(async {
        keyring()
            .await?
            .create_item(LABEL, &attrs, secret, true)
            .await
            .map_err(|e| e.to_string())
    })
    .await
}

/// Hatırlanan ana parolayı siler.
pub async fn forget(vault: &Path) -> Result<(), String> {
    let attrs = attributes(vault);
    with_timeout(async {
        keyring()
            .await?
            .delete(&attrs)
            .await
            .map_err(|e| e.to_string())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gerçek bir Secret Service ister; kullanıcının anahtarlığına yazmamak
    /// için yalnızca `SSHALPEREN_KEYRING_TEST=1` ile, geçici bir
    /// gnome-keyring-daemon'a karşı koşar (bkz. docs/DEVELOPMENT.md).
    #[test]
    fn remember_load_forget() {
        if std::env::var_os("SSHALPEREN_KEYRING_TEST").is_none() {
            return;
        }
        let _guard = crate::model::MAIN_CONTEXT_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            ctx.block_on(async {
                let vault = Path::new("/tmp/sshalperen-keyring-test/vault.bin");
                let _ = forget(vault).await;
                assert!(load(vault).await.is_none());
                save(vault, &Secret::new("çok gizli ana parola"))
                    .await
                    .unwrap();
                assert_eq!(load(vault).await.unwrap().expose(), "çok gizli ana parola");
                // Başka kasanın kaydı karışmaz.
                assert!(load(Path::new("/tmp/başka/vault.bin")).await.is_none());
                save(vault, &Secret::new("yeni parola")).await.unwrap();
                assert_eq!(load(vault).await.unwrap().expose(), "yeni parola");
                forget(vault).await.unwrap();
                assert!(load(vault).await.is_none());
            })
        })
        .unwrap();
    }
}
