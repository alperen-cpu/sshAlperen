//! `sshalperen mcp` (ADR 0029): yapay zekâ aracının başlattığı köprü. GTK
//! başlatılmaz. stdin/stdout'ta MCP (`domain::mcp`) konuşur, araç çağrılarını
//! açık uygulamanın soketine iletir. Yetkisi yoktur: izin, onay, bağlantı ve
//! kayıt uygulamadadır.
//!
//! Her çağrı kendi iş parçacığında ve kendi soket bağlantısında bekler; araç
//! vazgeçerse (ya da köprü kapanırsa) bağlantı kapanır, uygulama isteği bırakır.

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};

use domain::ai::{MAX_REQUEST, Reply, Request};
use domain::mcp::{self, Incoming};

/// Aracın gönderebileceği en uzun satır.
const MAX_LINE: u64 = 1024 * 1024;
/// Uygulamanın cevabı en çok bu kadar okunur.
const MAX_REPLY: u64 = 1024 * 1024;

/// Bekleyen çağrılar: istek kimliği (JSON metni) → soket bağlantısı.
type Pending = Arc<Mutex<HashMap<String, UnixStream>>>;

pub fn requested() -> bool {
    std::env::args_os().nth(1).is_some_and(|a| a == "mcp")
}

pub fn run() -> ExitCode {
    let pending = Pending::default();
    let mut input = std::io::stdin().lock();
    loop {
        let mut line = Vec::new();
        match (&mut input).take(MAX_LINE).read_until(b'\n', &mut line) {
            Ok(0) => return ExitCode::SUCCESS,
            Ok(_) if line.last() == Some(&b'\n') || (line.len() as u64) < MAX_LINE => {}
            // Aşırı uzun satır: ileti sınırı kaybolur, sürdürülemez.
            Ok(_) | Err(_) => return ExitCode::FAILURE,
        }
        let text = String::from_utf8_lossy(&line);
        if text.trim().is_empty() {
            continue;
        }
        match mcp::handle(&text, env!("CARGO_PKG_VERSION")) {
            Incoming::Reply(reply) => {
                if !send(&reply) {
                    return ExitCode::FAILURE;
                }
            }
            Incoming::Call { id, request } => {
                let pending = Arc::clone(&pending);
                std::thread::spawn(move || {
                    let key = id.to_string();
                    let reply = ask_app(&request, &key, &pending);
                    // Vazgeçilen çağrıya cevap gönderilmez.
                    if let Some(reply) = reply {
                        send(&mcp::tool_result(&id, &reply));
                    }
                });
            }
            Incoming::Cancel(id) => {
                if let Some(stream) = lock(&pending).remove(&id.to_string()) {
                    let _ = stream.shutdown(Shutdown::Both);
                }
            }
            Incoming::Ignore => {}
        }
    }
}

fn lock(pending: &Pending) -> std::sync::MutexGuard<'_, HashMap<String, UnixStream>> {
    pending.lock().unwrap_or_else(PoisonError::into_inner)
}

fn send(line: &str) -> bool {
    let mut out = std::io::stdout().lock();
    out.write_all(line.as_bytes())
        .and_then(|()| out.write_all(b"\n"))
        .and_then(|()| out.flush())
        .is_ok()
}

/// İsteği uygulamaya iletir ve cevabı bekler (kullanıcı onaylarken sürer).
/// `None`: araç vazgeçti.
fn ask_app(request: &Request, key: &str, pending: &Pending) -> Option<Reply> {
    let unreachable = || {
        Reply::error(
            "sshAlperen'e ulaşılamadı. Kullanıcının uygulamayı açması ve Tercihler › Yapay \
             zekâ bölümünden erişimi açması gerekiyor.",
        )
    };
    let Some(mut stream) =
        store::paths::ai_socket(crate::DEVEL).and_then(|path| UnixStream::connect(path).ok())
    else {
        return Some(unreachable());
    };
    let Ok(clone) = stream.try_clone() else {
        return Some(unreachable());
    };
    lock(pending).insert(key.to_string(), clone);
    let reply = exchange(&mut stream, request);
    lock(pending).remove(key)?;
    Some(reply)
}

fn exchange(stream: &mut UnixStream, request: &Request) -> Reply {
    let mut line = match serde_json::to_vec(request) {
        Ok(line) if line.len() < MAX_REQUEST => line,
        _ => return Reply::error("İstek çok büyük."),
    };
    line.push(b'\n');
    let mut answer = Vec::new();
    let read = stream
        .write_all(&line)
        .and_then(|()| stream.take(MAX_REPLY).read_to_end(&mut answer));
    match read {
        Ok(_) => serde_json::from_slice(&answer)
            .unwrap_or_else(|_| Reply::error("sshAlperen isteği yarıda bıraktı (kapandı mı?).")),
        Err(e) => Reply::error(format!("sshAlperen ile bağlantı koptu: {e}")),
    }
}
