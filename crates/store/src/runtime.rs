//! Oturum süresince yaşayan dosyalar: ssh paylaşım soketleri, askpass soketi,
//! kasadan çıkarılan geçici anahtarlar (ADR 0006, 0008).
//!
//! Konum `$XDG_RUNTIME_DIR/sshalperen/<pid>`: bellekte (tmpfs), yalnızca
//! kullanıcıya açık (`0700`), oturum kapanınca sistem siler. Her süreç kendi
//! dizinini kullanır; böylece aynı anda çalışan geliştirme sürümü ile günlük
//! sürüm birbirinin dosyasına dokunmaz. Açılışta, artık çalışmayan
//! süreçlerden kalan dizinler silinir (uygulama çöktüyse).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::{paths, secure_fs};

/// Bu sürecin çalışma dizini; ilk çağrıda hazırlanır. `XDG_RUNTIME_DIR`
/// yoksa ya da güvenli değilse `None` (kalıcı diske düşülmez).
pub fn process_dir() -> Option<&'static Path> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let base = paths::runtime_dir()?;
        secure_fs::ensure_private_dir(&base).ok()?;
        remove_stale(&base);
        let dir = base.join(std::process::id().to_string());
        secure_fs::ensure_private_dir(&dir).ok()?;
        Some(dir)
    })
    .as_deref()
}

/// Uygulama kapanırken: bu sürecin dizinini siler.
pub fn cleanup() {
    if let Some(dir) = process_dir() {
        let _ = fs::remove_dir_all(dir);
    }
}

fn remove_stale(base: &Path) {
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        let alive = Path::new("/proc").join(pid.to_string()).exists();
        // Yalnızca kendi dizinlerimiz (sembolik bağ değil, gerçek dizin).
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if !alive && is_dir {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}
