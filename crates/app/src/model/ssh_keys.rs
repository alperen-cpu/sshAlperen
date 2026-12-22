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
use gtk::gio::prelude::*;
use gtk::{gio, glib};
use zeroize::Zeroizing;

use super::askpass::AskpassServer;

const TIMEOUT: Duration = Duration::from_secs(15);

/// Kasada gösterilecek bilgiler.
#[derive(Debug, Clone)]
pub struct KeyInfo {
    /// Eski biçimde (PEM/PKCS#8) şifreli anahtar, parolası ya da `.pub`
    /// dosyası olmadan okunamaz: o zaman `None`.
    pub fingerprint: Option<Fingerprint>,
    /// Şifreli anahtarda parola verilmediyse bilinmeyebilir.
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
    /// Yeni Ed25519 anahtar üretir; özel anahtarı döner. `passphrase`
    /// verilirse anahtar onunla şifrelenir (askpass köprüsüyle; parola komut
    /// satırına yazılmaz).
    pub async fn generate(
        &self,
        label: &HostLabel,
        passphrase: Option<&Secret>,
    ) -> Result<Secret, String> {
        let (path, temp) = temp_path("gen")?;
        run(&keygen::generate(&self.programs, &path, label), &[])
            .await
            .map_err(|e| format!("Anahtar üretilemedi: {e}"))?;
        if let Some(pass) = passphrase.filter(|p| !p.is_empty()) {
            let server = self
                .askpass
                .as_ref()
                .ok_or("Anahtar parolası verilemiyor (askpass köprüsü yok)")?;
            let plan = AskpassPlan::default().with_keygen_new_passphrase(pass.clone());
            let (env, token) = server.register(plan);
            let result = run(&keygen::set_passphrase(&self.programs, &path), &env).await;
            server.unregister(&token);
            result.map_err(|e| format!("Anahtar parolası konamadı: {e}"))?;
        }
        let text = store::secure_fs::read_private(&temp.0)
            .map_err(|e| e.to_string())?
            .ok_or("Anahtar dosyası oluşmadı")?;
        Ok(Secret::new(Zeroizing::new(text).as_str()))
    }

    /// Anahtarı doğrular; parmak izi ve (bulunabilirse) genel anahtarı çıkarır.
    /// `passphrase`: şifreli anahtarın parolası; yanlışsa hata.
    /// `public_hint`: bilinen genel anahtar (ör. dosyanın yanındaki `.pub`);
    /// parolasız okunamayan şifreli anahtarda parmak izi için kullanılır.
    pub async fn inspect(
        &self,
        private: &Secret,
        passphrase: Option<&Secret>,
        public_hint: Option<&str>,
    ) -> Result<KeyInfo, String> {
        if !keygen::looks_like_private_key(private.expose()) {
            return Err(
                "Bu bir SSH özel anahtarı değil (-----BEGIN … PRIVATE KEY----- ile başlamalı)"
                    .into(),
            );
        }
        let (path, temp) = temp_path("imp")?;
        let text = keygen::normalize_private_key(private.expose());
        store::secure_fs::create_private_new(&temp.0, text.as_bytes())
            .map_err(|e| e.to_string())?;

        // Önce parolasız: başarılıysa anahtar şifreli değildir.
        let plain = run(&keygen::public_key(&self.programs, &path, false), &[]).await;
        if let Some(public) = plain.ok().as_deref().and_then(keygen::parse_public_key) {
            let fingerprint = self.fingerprint(&path).await;
            if fingerprint.is_none() {
                return Err("Anahtar okunamadı".into());
            }
            return Ok(KeyInfo {
                fingerprint,
                public_key: Some(public),
                encrypted: false,
            });
        }

        let public_key = match passphrase.filter(|p| !p.is_empty()) {
            Some(pass) => {
                let server = self
                    .askpass
                    .as_ref()
                    .ok_or("Anahtar parolası verilemiyor (askpass köprüsü yok)")?;
                let plan =
                    AskpassPlan::default().with_keygen_passphrase(path.as_str(), pass.clone());
                let (env, token) = server.register(plan);
                let result = run(&keygen::public_key(&self.programs, &path, true), &env).await;
                server.unregister(&token);
                let out = result.map_err(|e| {
                    if is_wrong_passphrase(&e) {
                        "Anahtar parolası yanlış".to_string()
                    } else {
                        format!("Anahtar okunamadı: {e}")
                    }
                })?;
                let public = keygen::parse_public_key(&out)
                    .ok_or("Anahtar okunamadı: genel anahtar çıkarılamadı")?;
                Some(public)
            }
            None => public_hint.and_then(keygen::parse_public_key),
        };

        // OpenSSH biçiminde genel kısım şifresizdir; eski biçimlerde (PEM)
        // parmak izi genel anahtardan, kendi geçici dosyasında hesaplanır.
        let mut fingerprint = self.fingerprint(&path).await;
        if fingerprint.is_none()
            && let Some(public) = &public_key
            && let Ok((pub_path, _pub_temp)) = temp_path("imp-pub")
            && store::secure_fs::create_private_new(
                std::path::Path::new(pub_path.as_str()),
                format!("{public}\n").as_bytes(),
            )
            .is_ok()
        {
            fingerprint = self.fingerprint(&pub_path).await;
        }
        Ok(KeyInfo {
            fingerprint,
            public_key,
            encrypted: true,
        })
    }

    async fn fingerprint(&self, path: &RuntimePath) -> Option<Fingerprint> {
        let out = run(&keygen::fingerprint(&self.programs, path), &[])
            .await
            .ok()?;
        Fingerprint::parse(&out)
    }
}

/// Komutu kabuksuz çalıştırır; başarılıysa stdout'u döner.
async fn run(command: &CommandLine, env: &[String]) -> Result<String, String> {
    let launcher = gio::SubprocessLauncher::new(
        // stdin /dev/null: ssh-keygen terminalden bir şey soramaz. stderr
        // yalnızca hata nedenini göstermek için okunur (anahtar içermez).
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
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
    let (stdout, stderr) = result.map_err(|e| e.to_string())?;
    if ok {
        return Ok(stdout.map(|s| s.to_string()).unwrap_or_default());
    }
    // ssh-keygen'in son satırı nedeni söyler ("incorrect passphrase…",
    // "invalid format", "error in libcrypto"…).
    let reason = stderr
        .as_deref()
        .and_then(|e| e.lines().rev().find(|l| !l.trim().is_empty()))
        .map(|l| l.trim().chars().take(200).collect::<String>())
        .unwrap_or_else(|| "ssh-keygen başarısız oldu".to_string());
    Err(reason)
}

/// `ssh-keygen` hatası yanlış parola mı?
pub fn is_wrong_passphrase(error: &str) -> bool {
    let e = error.to_lowercase();
    e.contains("incorrect passphrase")
        || e.contains("bad passphrase")
        || e.contains("parolası yanlış")
}

/// Kullanıcının seçtiği anahtar dosyasını okur (en fazla 64 KiB); yanında
/// `.pub` varsa genel anahtarı da.
pub async fn read_key_file(file: &gio::File) -> Result<(Secret, Option<String>), String> {
    let info = file
        .query_info_future(
            gio::FILE_ATTRIBUTE_STANDARD_SIZE,
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::DEFAULT,
        )
        .await
        .map_err(|e| e.to_string())?;
    if usize::try_from(info.size()).map_or(true, |s| s > domain::keygen::MAX_KEY_LEN) {
        return Err("Dosya bir SSH anahtarı için çok büyük".into());
    }
    let (bytes, _) = file
        .load_contents_future()
        .await
        .map_err(|e| e.to_string())?;
    let bytes = zeroize::Zeroizing::new(bytes.to_vec());
    let private = std::str::from_utf8(&bytes)
        .map(|t| Secret::new(keygen::normalize_private_key(t).as_str()))
        .map_err(|_| "Dosya metin değil; SSH özel anahtarı seç".to_string())?;
    let public = match file.parent().zip(file.basename()) {
        Some((dir, name)) => {
            let mut pub_name = name.into_os_string();
            pub_name.push(".pub");
            dir.child(pub_name)
                .load_contents_future()
                .await
                .ok()
                .and_then(|(b, _)| String::from_utf8(b.to_vec()).ok())
                .and_then(|t| domain::keygen::parse_public_key(&t))
        }
        None => None,
    };
    Ok((private, public))
}

/// ssh'nin bir anahtar dosyasını kullanmasını engelleyen sorun.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFileProblem {
    /// Grup ya da başkaları okuyabiliyor: ssh anahtarı yok sayar.
    TooOpen,
    /// Windows satır sonları (`\r\n`): ssh "error in libcrypto" der.
    WindowsLineEndings,
}

/// Anahtar dosyasında ssh'nin onu kullanmasını engelleyen bir sorun var mı?
/// Dosya yoksa ya da okunamıyorsa `None` (onu ssh kendisi söyler).
pub async fn file_problem(file: &gio::File) -> Option<KeyFileProblem> {
    let info = file
        .query_info_future(
            &format!(
                "{},{}",
                gio::FILE_ATTRIBUTE_UNIX_MODE,
                gio::FILE_ATTRIBUTE_STANDARD_SIZE
            ),
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::DEFAULT,
        )
        .await
        .ok()?;
    if info.attribute_uint32(gio::FILE_ATTRIBUTE_UNIX_MODE) & 0o077 != 0 {
        return Some(KeyFileProblem::TooOpen);
    }
    if usize::try_from(info.size()).map_or(true, |s| s > keygen::MAX_KEY_LEN) {
        return None;
    }
    let (bytes, _) = file.load_contents_future().await.ok()?;
    let bytes = Zeroizing::new(bytes.to_vec());
    keygen::has_carriage_returns(&bytes).then_some(KeyFileProblem::WindowsLineEndings)
}

/// ssh'nin kullanamayacağı (izinleri açık ya da Windows satır sonlu) anahtar
/// dosyasının düzeltilmiş içeriği; ssh'ye geçici `0600` dosyayla verilir.
/// Kullanıcının dosyasına dokunulmaz. Sorun yoksa, dosya bu kullanıcıya ait
/// düzenli bir dosya değilse ya da anahtar gibi görünmüyorsa `None`: o zaman
/// ssh dosyayı her zamanki gibi kendisi dener.
pub async fn usable_copy(file: &gio::File) -> Option<Zeroizing<String>> {
    file_problem(file).await?;
    let info = file
        .query_info_future(
            &format!(
                "{},{},{}",
                gio::FILE_ATTRIBUTE_STANDARD_TYPE,
                gio::FILE_ATTRIBUTE_UNIX_UID,
                gio::FILE_ATTRIBUTE_STANDARD_SIZE
            ),
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            glib::Priority::DEFAULT,
        )
        .await
        .ok()?;
    // Başkasının anahtarını (ya da bağlantıyla gösterilen dosyayı) kopyalamayız.
    if info.file_type() != gio::FileType::Regular
        || info.attribute_uint32(gio::FILE_ATTRIBUTE_UNIX_UID) != rustix::process::getuid().as_raw()
        || usize::try_from(info.size()).map_or(true, |s| s > keygen::MAX_KEY_LEN)
    {
        return None;
    }
    let (bytes, _) = file.load_contents_future().await.ok()?;
    let bytes = Zeroizing::new(bytes.to_vec());
    let text = std::str::from_utf8(&bytes).ok()?;
    if !text.trim_start().starts_with("-----BEGIN ") {
        return None;
    }
    Some(keygen::normalize_private_key(text))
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
        let _guard = crate::model::MAIN_CONTEXT_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            ctx.block_on(async {
                let t = tools();
                let label = HostLabel::new("deneme anahtarı").unwrap();
                // Askpass köprüsü yoksa parola komut satırına düşmez: hata.
                assert!(t.generate(&label, Some(&Secret::new("pp"))).await.is_err());
                let private = t.generate(&label, None).await.unwrap();
                assert!(private.expose().contains("BEGIN OPENSSH PRIVATE KEY"));
                let info = t.inspect(&private, None, None).await.unwrap();
                let fp = info.fingerprint.clone().unwrap();
                assert_eq!(fp.algorithm, "ED25519");
                assert!(fp.fingerprint.starts_with("SHA256:"));
                assert!(!info.encrypted);
                assert!(info.public_key.unwrap().ends_with(" deneme anahtarı"));
                // Windows'tan gelmiş (\r\n) anahtar da okunur.
                let crlf = Secret::new(private.expose().replace('\n', "\r\n").as_str());
                let info = t.inspect(&crlf, None, None).await.unwrap();
                assert_eq!(info.fingerprint.unwrap(), fp);
                assert!(
                    t.inspect(&Secret::new("merhaba"), None, None)
                        .await
                        .is_err(),
                    "anahtar olmayan metin reddedilmeli"
                );
            })
        })
        .unwrap();
    }

    /// Eski PEM biçiminde şifreli anahtar: parolasız parmak izi çıkmaz,
    /// yanındaki `.pub` verilirse çıkar.
    #[test]
    fn legacy_encrypted_key_uses_public_hint() {
        if std::env::var_os("XDG_RUNTIME_DIR").is_none()
            || !std::path::Path::new("/usr/bin/ssh-keygen").exists()
        {
            return;
        }
        let dir = std::env::temp_dir().join(format!("sshalperen-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("k");
        let ok = std::process::Command::new("/usr/bin/ssh-keygen")
            .args(["-q", "-t", "ecdsa", "-m", "PEM", "-N", "deneme123", "-f"])
            .arg(&path)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let private = Secret::new(std::fs::read_to_string(&path).unwrap().as_str());
        let public = std::fs::read_to_string(path.with_extension("pub")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();

        let _guard = crate::model::MAIN_CONTEXT_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            ctx.block_on(async {
                let t = tools();
                let bare = t.inspect(&private, None, None).await.unwrap();
                assert!(bare.encrypted);
                assert!(bare.fingerprint.is_none());
                let hinted = t.inspect(&private, None, Some(&public)).await.unwrap();
                assert!(hinted.encrypted);
                assert_eq!(hinted.fingerprint.unwrap().algorithm, "ECDSA");
            })
        })
        .unwrap();
    }

    #[test]
    fn detects_key_file_problems() {
        use std::os::unix::fs::PermissionsExt;
        let _guard = crate::model::MAIN_CONTEXT_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("sshalperen-perm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("k");
        let ctx = glib::MainContext::new();
        let check = |text: &str, mode: u32| {
            // Bir önceki durum salt okunur bırakmış olabilir.
            let _ = std::fs::remove_file(&path);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            ctx.block_on(file_problem(&gio::File::for_path(&path)))
        };
        assert_eq!(check("x\n", 0o664), Some(KeyFileProblem::TooOpen));
        assert_eq!(check("x\r\n", 0o640), Some(KeyFileProblem::TooOpen));
        assert_eq!(check("x\n", 0o600), None);
        assert_eq!(check("x\n", 0o400), None);
        assert_eq!(
            check("x\r\n", 0o600),
            Some(KeyFileProblem::WindowsLineEndings)
        );
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            ctx.block_on(file_problem(&gio::File::for_path(&path))),
            None
        );
    }

    #[test]
    fn usable_copy_fixes_only_broken_keys() {
        use std::os::unix::fs::PermissionsExt;
        let _guard = crate::model::MAIN_CONTEXT_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("sshalperen-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("k");
        let ctx = glib::MainContext::new();
        let copy = |text: &str, mode: u32| {
            let _ = std::fs::remove_file(&path);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            let out = ctx.block_on(usable_copy(&gio::File::for_path(&path)));
            out.map(|t| t.to_string())
        };
        let key =
            "-----BEGIN OPENSSH PRIVATE KEY-----\r\nabc\r\n-----END OPENSSH PRIVATE KEY-----\r\n";
        let fixed = "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----\n";
        // Sorunsuz dosya ssh'ye olduğu gibi gider.
        assert_eq!(copy(fixed, 0o600), None);
        // İzinleri açık ya da Windows satır sonlu: düzeltilmiş kopya.
        assert_eq!(copy(fixed, 0o644).as_deref(), Some(fixed));
        assert_eq!(copy(key, 0o600).as_deref(), Some(fixed));
        assert_eq!(copy(key, 0o664).as_deref(), Some(fixed));
        // Anahtara benzemeyen dosya kopyalanmaz.
        assert_eq!(copy("merhaba\n", 0o644), None);
        // Bağlantı izlenmez.
        let link = dir.join("l");
        copy(key, 0o644);
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert_eq!(ctx.block_on(usable_copy(&gio::File::for_path(&link))), None);
        // Kullanıcının dosyası değişmez.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), key);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
