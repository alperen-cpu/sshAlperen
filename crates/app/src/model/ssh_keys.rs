//! Anahtarlık için `ssh-keygen` işleri (ADR 0007): yeni anahtar üretme,
//! içe aktarılan anahtarın parmak izi ve genel anahtarı.
//!
//! Komutlar `domain::keygen`de üretilir, kabuksuz çalışır. Anahtar, bu
//! sürecin çalışma dizininde (bellekte, `0700`) `0600` geçici dosyadır ve iş
//! bitince silinir. Anahtar parolası komut satırına yazılmaz; gerekiyorsa
//! askpass köprüsüyle yalnızca o `ssh-keygen` sürecine verilir.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use domain::askpass::AskpassPlan;
use domain::keygen::{self, Fingerprint};
use domain::{CommandLine, HostLabel, Programs, RuntimePath, Secret};
use gtk::{gio, glib};
use zeroize::Zeroizing;

use super::askpass::AskpassServer;

const TIMEOUT: Duration = Duration::from_secs(15);

/// Kasada gösterilecek bilgiler.
#[derive(Debug, Clone)]
pub struct KeyInfo {
    pub algorithm: String,
    pub fingerprint: String,
    /// Şifreli anahtarda parola verilmediyse bilinmez.
    pub public_key: Option<String>,
    pub encrypted: bool,
}

/// `ssh-keygen` araçları; anahtarlık ekranı ve içe aktarma kullanır.
#[derive(Debug, Clone)]
pub struct KeyTools {
    pub programs: Programs,
    pub askpass: Option<Rc<AskpassServer>>,
}

/// Silinene kadar yaşayan geçici dosya.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = store::secure_fs::remove_private(&self.0);
        let mut public = self.0.clone().into_os_string();
        public.push(".pub");
        let _ = store::secure_fs::remove_private(&PathBuf::from(public));
    }
}

fn temp_path(prefix: &str) -> Result<(RuntimePath, TempFile), String> {
    let dir = store::runtime::process_dir().ok_or("Çalışma dizini yok (XDG_RUNTIME_DIR)")?;
    let path = dir.join(format!("{prefix}-{}", glib::uuid_string_random()));
    let runtime = RuntimePath::new(path.to_str().ok_or("geçersiz yol")?)
        .map_err(|e| format!("geçici yol: {e}"))?;
    Ok((runtime, TempFile(path)))
}

impl KeyTools {
    /// Yeni Ed25519 anahtar üretir; özel anahtarı döner.
    pub async fn generate(&self, label: &HostLabel) -> Result<Secret, String> {
        let (path, temp) = temp_path("gen")?;
        run(&keygen::generate(&self.programs, &path, label), &[])
            .await
            .map_err(|e| format!("Anahtar üretilemedi: {e}"))?;
        let text = store::secure_fs::read_private(&temp.0)
            .map_err(|e| e.to_string())?
            .ok_or("Anahtar dosyası oluşmadı")?;
        Ok(Secret::new(Zeroizing::new(text).as_str()))
    }

    /// Anahtarı doğrular; parmak izi ve (bulunabilirse) genel anahtarı çıkarır.
    /// `passphrase`: şifreli anahtarın parolası; yanlışsa hata.
    pub async fn inspect(
        &self,
        private: &Secret,
        passphrase: Option<&Secret>,
    ) -> Result<KeyInfo, String> {
        if !keygen::looks_like_private_key(private.expose()) {
            return Err(
                "Bu bir SSH özel anahtarı değil (-----BEGIN … PRIVATE KEY----- ile başlamalı)"
                    .into(),
            );
        }
        let (path, temp) = temp_path("imp")?;
        let mut text = Zeroizing::new(private.expose().trim().to_string());
        text.push('\n');
        store::secure_fs::create_private_new(&temp.0, text.as_bytes())
            .map_err(|e| e.to_string())?;

        let out = run(&keygen::fingerprint(&self.programs, &path), &[])
            .await
            .map_err(|_| "Anahtar okunamadı".to_string())?;
        let fp = Fingerprint::parse(&out).ok_or("Anahtar okunamadı")?;

        // Önce parolasız: başarılıysa anahtar şifreli değildir.
        let plain = run(&keygen::public_key(&self.programs, &path, false), &[]).await;
        if let Some(public) = plain.ok().as_deref().and_then(keygen::parse_public_key) {
            return Ok(KeyInfo {
                algorithm: fp.algorithm,
                fingerprint: fp.fingerprint,
                public_key: Some(public),
                encrypted: false,
            });
        }
        let public_key = match (passphrase.filter(|p| !p.is_empty()), &self.askpass) {
            (Some(pass), Some(server)) => {
                let plan =
                    AskpassPlan::default().with_keygen_passphrase(path.as_str(), pass.clone());
                let (env, token) = server.register(plan);
                let result = run(&keygen::public_key(&self.programs, &path, true), &env).await;
                server.unregister(&token);
                let public = result
                    .ok()
                    .as_deref()
                    .and_then(keygen::parse_public_key)
                    .ok_or("Anahtar parolası yanlış")?;
                Some(public)
            }
            _ => None,
        };
        Ok(KeyInfo {
            algorithm: fp.algorithm,
            fingerprint: fp.fingerprint,
            public_key,
            encrypted: true,
        })
    }
}

/// Komutu kabuksuz çalıştırır; başarılıysa stdout'u döner.
async fn run(command: &CommandLine, env: &[String]) -> Result<String, String> {
    let launcher = gio::SubprocessLauncher::new(
        // stdin /dev/null: ssh-keygen terminalden bir şey soramaz.
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    );
    for pair in env {
        if let Some((k, v)) = pair.split_once('=') {
            launcher.setenv(k, v, true);
        }
    }
    let argv: Vec<&OsStr> = command.argv().iter().map(OsStr::new).collect();
    let process = launcher.spawn(&argv).map_err(|e| e.to_string())?;
    // Zaman aşımı: kaynak çalıştıysa kimliği bırakılır, çalışmadıysa sonda kaldırılır.
    let pending = Rc::new(std::cell::Cell::new(None::<glib::SourceId>));
    pending.set(Some(glib::timeout_add_local_once(
        TIMEOUT,
        glib::clone!(
            #[strong]
            process,
            #[strong]
            pending,
            move || {
                pending.take();
                process.force_exit();
            }
        ),
    )));
    let result = process.communicate_utf8_future(None).await;
    if let Some(source) = pending.take() {
        source.remove();
    }
    let ok = process.is_successful();
    let (stdout, _) = result.map_err(|e| e.to_string())?;
    ok.then(|| stdout.map(|s| s.to_string()).unwrap_or_default())
        .ok_or_else(|| "ssh-keygen başarısız oldu".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> KeyTools {
        KeyTools {
            programs: Programs {
                ssh: "/usr/bin/ssh".into(),
                ssh_keygen: "/usr/bin/ssh-keygen".into(),
                shell: "/bin/sh".into(),
            },
            askpass: None,
        }
    }

    #[test]
    fn generate_and_inspect_with_real_ssh_keygen() {
        if std::env::var_os("XDG_RUNTIME_DIR").is_none()
            || !std::path::Path::new("/usr/bin/ssh-keygen").exists()
        {
            return;
        }
        let ctx = glib::MainContext::default();
        ctx.block_on(async {
            let t = tools();
            let label = HostLabel::new("deneme anahtarı").unwrap();
            let private = t.generate(&label).await.unwrap();
            assert!(private.expose().contains("BEGIN OPENSSH PRIVATE KEY"));
            let info = t.inspect(&private, None).await.unwrap();
            assert_eq!(info.algorithm, "ED25519");
            assert!(info.fingerprint.starts_with("SHA256:"));
            assert!(!info.encrypted);
            assert!(info.public_key.unwrap().ends_with(" deneme anahtarı"));
            assert!(
                t.inspect(&Secret::new("merhaba"), None).await.is_err(),
                "anahtar olmayan metin reddedilmeli"
            );
        });
    }
}
