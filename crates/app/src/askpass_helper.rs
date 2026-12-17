//! `SSH_ASKPASS` yardımcısı (ADR 0008): `ssh` bir şey soracağı zaman
//! uygulamanın kendi programını bu kipte çalıştırır. GTK başlatılmaz.
//!
//! Soru uygulamaya iletilir. Uygulama kasadaki değeri verirse o yazdırılır;
//! "terminalde sor" derse (ya da uygulamaya ulaşılamazsa) soru, oturumun
//! terminalinde (`/dev/tty`) kullanıcıya sorulur. Parola soruları yazılırken
//! gizlenir. Hiçbir şey günlüğe yazılmaz.

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::time::Duration;

use domain::askpass::{
    ENV_NO_TTY, ENV_SOCKET, ENV_TOKEN, HostKeyQuestion, MAX_PROMPT, REPLY_SECRET, hides_input,
    is_key_passphrase_prompt,
};
use zeroize::Zeroizing;

/// Bu süreç askpass olarak mı çalıştırıldı?
pub fn requested() -> bool {
    std::env::var_os(ENV_SOCKET).is_some()
}

pub fn run() -> ExitCode {
    let prompt = std::env::args().nth(1).unwrap_or_default();
    let prompt: String = prompt.chars().take(MAX_PROMPT / 4).collect();
    // Terminalsiz oturumda (SFTP) soru yalnızca uygulamada sorulur.
    let no_tty = std::env::var_os(ENV_NO_TTY).is_some();
    let answer = ask_app(&prompt, no_tty).or_else(|| (!no_tty).then(|| ask_terminal(&prompt))?);
    match answer {
        Some(secret) => {
            let mut out = std::io::stdout().lock();
            let ok = out
                .write_all(secret.as_bytes())
                .and_then(|()| out.write_all(b"\n"))
                .and_then(|()| out.flush());
            if ok.is_ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        None => ExitCode::FAILURE,
    }
}

/// Uygulamaya sorar; kasada uygun değer yoksa `None`.
fn ask_app(prompt: &str, waits_user: bool) -> Option<Zeroizing<String>> {
    let socket = std::env::var_os(ENV_SOCKET)?;
    let token = std::env::var(ENV_TOKEN).ok()?;
    let mut stream = UnixStream::connect(socket).ok()?;
    let timeout = Duration::from_secs(10);
    // Host anahtarı ve anahtar parolası sorusunda (ve terminalsiz oturumda
    // her soruda) uygulama kullanıcının penceredeki cevabını bekleyebilir.
    // Soracak bir şeyi yoksa hemen "terminalde sor" der.
    let read_timeout = if waits_user
        || HostKeyQuestion::parse(prompt).is_some()
        || is_key_passphrase_prompt(prompt)
    {
        Duration::from_secs(30 * 60)
    } else {
        timeout
    };
    stream.set_read_timeout(Some(read_timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    stream.write_all(token.as_bytes()).ok()?;
    stream.write_all(b"\n").ok()?;
    stream.write_all(prompt.as_bytes()).ok()?;
    stream.shutdown(std::net::Shutdown::Write).ok()?;
    let mut reply = Zeroizing::new(Vec::new());
    stream.take(64 * 1024).read_to_end(&mut reply).ok()?;
    let (&kind, secret) = reply.split_first()?;
    if kind != REPLY_SECRET {
        return None;
    }
    String::from_utf8(secret.to_vec()).ok().map(Zeroizing::new)
}

/// Soruyu oturumun terminalinde sorar.
fn ask_terminal(prompt: &str) -> Option<Zeroizing<String>> {
    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .ok()?;
    tty.write_all(prompt.as_bytes()).ok()?;
    tty.flush().ok()?;
    let hide = hides_input(prompt);
    let saved = if hide {
        let saved = rustix::termios::tcgetattr(&tty).ok();
        if let Some(mut t) = saved.clone() {
            t.local_modes.remove(rustix::termios::LocalModes::ECHO);
            let _ = rustix::termios::tcsetattr(&tty, rustix::termios::OptionalActions::Flush, &t);
        }
        saved
    } else {
        None
    };
    let mut line = Zeroizing::new(String::new());
    let read = BufReader::new(&tty).read_line(&mut line);
    if let Some(t) = saved {
        let _ = rustix::termios::tcsetattr(&tty, rustix::termios::OptionalActions::Flush, &t);
        let _ = tty.write_all(b"\r\n");
    }
    match read {
        Ok(0) | Err(_) => None,
        Ok(_) => {
            let trimmed = line.trim_end_matches(['\n', '\r']).to_string();
            Some(Zeroizing::new(trimmed))
        }
    }
}
