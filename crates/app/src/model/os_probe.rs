//! Sunucunun işletim sistemini algılar (ADR 0006).
//!
//! `SessionSpec::probe_command`in ürettiği etkileşimsiz `ssh`yi kabuksuz
//! çalıştırır. stdin `/dev/null`dır, stderr atılır. Çıktının en fazla
//! `PROBE_OUTPUT_LIMIT` baytı okunur; 20 saniyede bitmezse süreç
//! sonlandırılır. Çıktı yalnızca `OsKind::detect`e verilir, günlüğe yazılmaz.

use std::cell::Cell;
use std::ffi::OsStr;
use std::rc::Rc;
use std::time::Duration;

use domain::os::PROBE_OUTPUT_LIMIT;
use domain::{CommandLine, OsKind};
use gtk::gio::prelude::*;
use gtk::{gio, glib};

const TIMEOUT: Duration = Duration::from_secs(20);

/// Komutu çalıştırır ve işletim sistemini döner; başarısızsa `None`
/// (parola isteyen host, ağ hatası, tanınmayan çıktı…).
pub async fn detect(command: &CommandLine) -> Option<OsKind> {
    let argv: Vec<&OsStr> = command.argv().iter().map(OsStr::new).collect();
    let process = gio::Subprocess::newv(
        &argv,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .map_err(|e| tracing::debug!("algılama başlatılamadı: {e}"))
    .ok()?;

    // Zaman aşımı: kaynak çalıştıysa kimliği bırakılır, çalışmadıysa sonda kaldırılır.
    let pending = Rc::new(Cell::new(None::<glib::SourceId>));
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

    let output = read_limited(&process).await;
    let success = process.wait_check_future().await.is_ok();
    if let Some(source) = pending.take() {
        source.remove();
    }
    if !success {
        return None;
    }
    OsKind::detect(&String::from_utf8_lossy(&output?))
}

/// stdout'u sınıra kadar okur; sınır aşılırsa süreci durdurur.
async fn read_limited(process: &gio::Subprocess) -> Option<Vec<u8>> {
    let stdout = process.stdout_pipe()?;
    let mut buf = Vec::new();
    loop {
        let bytes = stdout
            .read_bytes_future(4096, glib::Priority::DEFAULT)
            .await
            .ok()?;
        if bytes.is_empty() {
            return Some(buf);
        }
        buf.extend_from_slice(&bytes);
        if buf.len() >= PROBE_OUTPUT_LIMIT {
            process.force_exit();
            return Some(buf);
        }
    }
}
