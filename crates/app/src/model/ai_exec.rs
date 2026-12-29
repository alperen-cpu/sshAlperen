//! Onaylanan komutun çalıştırılması (ADR 0029): `ssh` süreci, süre sınırı,
//! durdurma ve sınırlı çıktı. Komut satırı `domain`den gelir
//! (`SessionSpec::remote_command`).

use std::cell::RefCell;
use std::ffi::OsStr;
use std::rc::Rc;
use std::time::Duration;

use domain::ai::{Capture, Outcome};
use domain::ai_root::{Marker, RootGate, Step};
use domain::vault::Secret;
use domain::{CommandLine, ExitStatus};
use gtk::gio::prelude::*;
use gtk::{gio, glib};

/// Süreç bittikten sonra borularda kalan çıktı için beklenen süre: ssh'nin
/// başlattığı bir yardımcı (ProxyCommand) boruyu açık tutarsa takılmasın.
const DRAIN: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub struct Finished {
    pub outcome: Outcome,
    pub stdout: Capture,
    pub stderr: Capture,
    /// Root istendi ama geçilemedi (komut çalışmadı): nedeni.
    pub root_failure: Option<String>,
}

/// `su` ile root'a geçiş: komut satırındaki işaret ve sorulunca verilecek parola.
#[derive(Debug)]
pub struct Root {
    pub marker: Marker,
    pub password: Secret,
}

/// Root komutu için yeni, tahmin edilemeyen işaret.
pub fn new_marker() -> Result<Marker, String> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    Ok(Marker::new(random))
}

/// Komutu çalıştırır; `timeout` saniyede bitmezse ya da `cancel` tetiklenirse
/// ssh sonlandırılır. O ana kadarki çıktı yine döner. `root` verilirse parola,
/// `su` sorduğunda bir kez stdin'e yazılır; `su`nun yazdıkları çıktıya girmez.
pub async fn run(
    command: &CommandLine,
    env: &[String],
    timeout: u32,
    cancel: &gio::Cancellable,
    root: Option<Root>,
) -> Result<Finished, String> {
    let mut flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE;
    // Root dışında stdin verilmez: GLib /dev/null bağlar.
    if root.is_some() {
        flags |= gio::SubprocessFlags::STDIN_PIPE;
    }
    let launcher = gio::SubprocessLauncher::new(flags);
    for pair in env {
        if let Some((k, v)) = pair.split_once('=') {
            launcher.setenv(k, v, true);
        }
    }
    let argv: Vec<&OsStr> = command.argv().iter().map(OsStr::new).collect();
    let process = launcher
        .spawn(&argv)
        .map_err(|e| format!("ssh başlatılamadı: {e}"))?;
    let (stdout, out_reader) = capture(process.stdout_pipe());
    let gate = root.as_ref().map(|r| {
        Rc::new(RefCell::new(Gate {
            gate: RootGate::new(r.marker.clone()),
            open: false,
        }))
    });
    let (stderr, err_reader) = match (&gate, root) {
        (Some(gate), Some(root)) => capture_root(
            process.stderr_pipe(),
            process.stdin_pipe(),
            Rc::clone(gate),
            root.password,
        ),
        _ => capture(process.stderr_pipe()),
    };

    let wait = glib::future_with_timeout(
        Duration::from_secs(u64::from(timeout)),
        process.wait_future(),
    );
    let outcome = match gio::CancellableFuture::new(wait, cancel.clone()).await {
        Err(_) => Outcome::Stopped,
        Ok(Err(_)) => Outcome::TimedOut(timeout),
        Ok(Ok(Err(e))) => {
            process.force_exit();
            return Err(format!("ssh beklenemedi: {e}"));
        }
        Ok(Ok(Ok(()))) if process.has_exited() => {
            Outcome::Exited(ExitStatus::Code(process.exit_status()))
        }
        Ok(Ok(Ok(()))) => Outcome::Exited(ExitStatus::Signal(process.term_sig())),
    };
    process.force_exit();
    for mut reader in [out_reader, err_reader].into_iter().flatten() {
        if glib::future_with_timeout(DRAIN, &mut reader).await.is_err() {
            reader.abort();
        }
    }
    Ok(Finished {
        outcome,
        stdout: stdout.take(),
        stderr: stderr.take(),
        root_failure: gate.and_then(|g| {
            let g = g.borrow();
            (!g.open).then(|| g.gate.failure())
        }),
    })
}

struct Gate {
    gate: RootGate,
    open: bool,
}

type Reader = glib::JoinHandle<()>;

fn capture(pipe: Option<gio::InputStream>) -> (Rc<RefCell<Capture>>, Option<Reader>) {
    let capture = Rc::new(RefCell::new(Capture::default()));
    let target = Rc::clone(&capture);
    let reader = pipe.map(|pipe| {
        glib::spawn_future_local(async move {
            while let Ok(bytes) = pipe
                .read_bytes_future(32 * 1024, glib::Priority::DEFAULT)
                .await
            {
                if bytes.is_empty() {
                    break;
                }
                target.borrow_mut().push(&bytes);
            }
        })
    });
    (capture, reader)
}

/// Root'a geçilene kadar stderr'i izler ve sorulunca parolayı yazar; sonrası
/// komutun stderr'idir. Yazdıktan ya da geçtikten sonra stdin kapanır.
fn capture_root(
    pipe: Option<gio::InputStream>,
    stdin: Option<gio::OutputStream>,
    gate: Rc<RefCell<Gate>>,
    password: Secret,
) -> (Rc<RefCell<Capture>>, Option<Reader>) {
    let capture = Rc::new(RefCell::new(Capture::default()));
    let target = Rc::clone(&capture);
    let reader = pipe.map(|pipe| {
        glib::spawn_future_local(async move {
            let mut stdin = stdin;
            while let Ok(bytes) = pipe
                .read_bytes_future(32 * 1024, glib::Priority::DEFAULT)
                .await
            {
                if bytes.is_empty() {
                    break;
                }
                if gate.borrow().open {
                    target.borrow_mut().push(&bytes);
                    continue;
                }
                let step = gate.borrow_mut().gate.push(&bytes);
                match step {
                    Step::Wait => {}
                    Step::SendPassword => {
                        if let Some(stdin) = stdin.take() {
                            let line = format!("{}\n", password.expose()).into_bytes();
                            let _ = stdin.write_all_future(line, glib::Priority::DEFAULT).await;
                            let _ = stdin.close_future(glib::Priority::DEFAULT).await;
                        }
                    }
                    Step::Opened(rest) => {
                        gate.borrow_mut().open = true;
                        target.borrow_mut().push(&rest);
                        if let Some(stdin) = stdin.take() {
                            let _ = stdin.close_future(glib::Priority::DEFAULT).await;
                        }
                    }
                }
            }
        })
    });
    (capture, reader)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use domain::session::test_command;

    use super::*;

    fn block<T>(future: impl Future<Output = T>) -> T {
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| ctx.block_on(future))
            .expect("test bağlamı")
    }

    #[test]
    fn returns_code_and_both_streams() {
        let cmd = test_command(&["/bin/sh", "-c", "cat; echo cikti; echo $X >&2; exit 3"]);
        let done = block(run(
            &cmd,
            &["X=hata".into()],
            10,
            &gio::Cancellable::new(),
            None,
        ))
        .unwrap();
        assert_eq!(done.outcome, Outcome::Exited(ExitStatus::Code(3)));
        assert_eq!(done.stdout.text(), "cikti\n");
        assert_eq!(done.stderr.text(), "hata\n");
    }

    #[test]
    fn timeout_and_stop_keep_partial_output() {
        let cmd = test_command(&["/bin/sh", "-c", "echo once; exec sleep 30"]);
        let start = Instant::now();
        let done = block(run(&cmd, &[], 1, &gio::Cancellable::new(), None)).unwrap();
        assert_eq!(done.outcome, Outcome::TimedOut(1));
        assert_eq!(done.stdout.text(), "once\n");

        let cancel = gio::Cancellable::new();
        let stop = cancel.clone();
        let done = block(async {
            glib::spawn_future_local(async move {
                glib::timeout_future(Duration::from_millis(300)).await;
                stop.cancel();
            });
            run(&cmd, &[], 20, &cancel, None).await
        })
        .unwrap();
        assert_eq!(done.outcome, Outcome::Stopped);
        assert_eq!(done.stdout.text(), "once\n");
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    /// `su` yerine geçen betik: parolayı sorar, tutarsa `-c` metnini çalıştırır.
    #[test]
    fn root_password_goes_only_to_su() {
        use domain::ai::RemoteCommand;
        const FAKE_SU: &str = "printf 'Karsilama\\nPassword: ' >&2; read -r p; \
            if [ \"$p\" = \"dogru parola'\" ]; then exec /bin/sh -c \"$1\"; \
            else echo 'su: Authentication failure' >&2; exit 1; fi";
        let try_su = |su: &str, password: &str| {
            let marker = new_marker().unwrap();
            let command = RemoteCommand::new("cat; echo cikti; echo hata >&2; exit 4").unwrap();
            // Uzak kabuğun yapacağı ayrıştırma: `su - root -c '…'` → `-c` metni.
            let line = domain::ai_root::su_command(&command, &marker);
            let line = line.replacen(
                "env LC_ALL=C /bin/su - root -c",
                "exec /bin/sh -c \"$0\" su",
                1,
            );
            let cmd = test_command(&["/bin/sh", "-c", &line, su]);
            let root = Root {
                marker,
                password: Secret::new(password),
            };
            block(run(&cmd, &[], 10, &gio::Cancellable::new(), Some(root))).unwrap()
        };
        let done = try_su(FAKE_SU, "dogru parola'");
        assert_eq!(done.root_failure, None);
        assert_eq!(done.outcome, Outcome::Exited(ExitStatus::Code(4)));
        assert_eq!(done.stdout.text(), "cikti\n");
        assert_eq!(done.stderr.text(), "hata\n");

        let done = try_su(FAKE_SU, "yanlis");
        let reason = done.root_failure.unwrap();
        assert!(reason.contains("Authentication failure"), "{reason}");
        assert!(!reason.contains("yanlis"));
        assert_eq!(done.stdout.total(), 0);

        // Zaten root: parola sorulmaz, komutun girdisine de düşmez.
        let done = try_su("exec /bin/sh -c \"$1\"", "gizli");
        assert_eq!(done.root_failure, None);
        assert_eq!(done.stdout.text(), "cikti\n");
    }

    #[test]
    fn large_output_is_bounded() {
        let cmd = test_command(&["/usr/bin/head", "-c", "5000000", "/dev/zero"]);
        let done = block(run(&cmd, &[], 20, &gio::Cancellable::new(), None)).unwrap();
        assert_eq!(done.stdout.total(), 5_000_000);
        assert!(done.stdout.text().len() < 100_000);
    }
}
