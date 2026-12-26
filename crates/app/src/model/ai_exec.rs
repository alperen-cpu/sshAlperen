//! Onaylanan komutun çalıştırılması (ADR 0029): `ssh` süreci, süre sınırı,
//! durdurma ve sınırlı çıktı. Komut satırı `domain`den gelir
//! (`SessionSpec::remote_command`).

use std::cell::RefCell;
use std::ffi::OsStr;
use std::rc::Rc;
use std::time::Duration;

use domain::ai::{Capture, Outcome};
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
}

/// Komutu çalıştırır; `timeout` saniyede bitmezse ya da `cancel` tetiklenirse
/// ssh sonlandırılır. O ana kadarki çıktı yine döner.
pub async fn run(
    command: &CommandLine,
    env: &[String],
    timeout: u32,
    cancel: &gio::Cancellable,
) -> Result<Finished, String> {
    // stdin verilmez: GLib /dev/null bağlar.
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    );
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
    let (stderr, err_reader) = capture(process.stderr_pipe());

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
    })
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
        let done = block(run(&cmd, &["X=hata".into()], 10, &gio::Cancellable::new())).unwrap();
        assert_eq!(done.outcome, Outcome::Exited(ExitStatus::Code(3)));
        assert_eq!(done.stdout.text(), "cikti\n");
        assert_eq!(done.stderr.text(), "hata\n");
    }

    #[test]
    fn timeout_and_stop_keep_partial_output() {
        let cmd = test_command(&["/bin/sh", "-c", "echo once; exec sleep 30"]);
        let start = Instant::now();
        let done = block(run(&cmd, &[], 1, &gio::Cancellable::new())).unwrap();
        assert_eq!(done.outcome, Outcome::TimedOut(1));
        assert_eq!(done.stdout.text(), "once\n");

        let cancel = gio::Cancellable::new();
        let stop = cancel.clone();
        let done = block(async {
            glib::spawn_future_local(async move {
                glib::timeout_future(Duration::from_millis(300)).await;
                stop.cancel();
            });
            run(&cmd, &[], 20, &cancel).await
        })
        .unwrap();
        assert_eq!(done.outcome, Outcome::Stopped);
        assert_eq!(done.stdout.text(), "once\n");
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn large_output_is_bounded() {
        let cmd = test_command(&["/usr/bin/head", "-c", "5000000", "/dev/zero"]);
        let done = block(run(&cmd, &[], 20, &gio::Cancellable::new())).unwrap();
        assert_eq!(done.stdout.total(), 5_000_000);
        assert!(done.stdout.text().len() < 100_000);
    }
}
