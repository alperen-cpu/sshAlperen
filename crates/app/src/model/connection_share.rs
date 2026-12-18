//! Sekmeler (ve SFTP) arasında bağlantı paylaşımı (ADR 0023): aynı hedefe
//! açılan oturumlar tek `ControlMaster` soketini kullanır. Soketler bu
//! sürecin çalışma dizinindedir; uygulama kapanırken ana bağlantılar
//! `ssh -O exit` ile kapatılır.

use std::cell::RefCell;
use std::collections::HashMap;
use std::process::{Command, Stdio};

use domain::{CommandLine, Programs, RuntimePath, SessionSpec};

thread_local! {
    /// Paylaşım anahtarı → (soket, ana bağlantıyı kapatma komutu).
    static SOCKETS: RefCell<HashMap<String, (RuntimePath, CommandLine)>> =
        RefCell::new(HashMap::new());
}

/// Bu hedefin paylaşım soketi; yoksa yeni (rastgele adlı) bir yol ayrılır.
/// Yerel kabukta ya da çalışma dizini yoksa `None`.
pub fn socket_for(spec: &SessionSpec, programs: &Programs) -> Option<RuntimePath> {
    let key = spec.share_key()?;
    SOCKETS.with_borrow_mut(|sockets| {
        if let Some((path, _)) = sockets.get(&key) {
            return Some(path.clone());
        }
        let path = super::os_probe::new_control_socket()?;
        let exit = spec.control_exit_command(programs, &path)?;
        sockets.insert(key, (path.clone(), exit));
        Some(path)
    })
}

/// Uygulama kapanırken: açık ana bağlantıları kapatır (yoksa
/// `ControlPersist` süresi dolana kadar arka planda kalırlardı).
pub fn close_all() {
    let commands: Vec<CommandLine> = SOCKETS.with_borrow_mut(|sockets| {
        sockets
            .drain()
            .filter(|(_, (path, _))| super::os_probe::socket_ready(path))
            .map(|(_, (_, exit))| exit)
            .collect()
    });
    let children: Vec<_> = commands
        .iter()
        .filter_map(|cmd| {
            let (program, args) = cmd.argv().split_first()?;
            Command::new(program)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| tracing::debug!("ana bağlantı kapatılamadı: {e}"))
                .ok()
        })
        .collect();
    for mut child in children {
        let _ = child.wait();
    }
}
