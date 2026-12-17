//! Kasadaki parolaları `ssh`ye veren köprünün uygulama tarafı (ADR 0008).
//!
//! Uygulama, kendi çalışma dizininde (`store::runtime`, `0700`) bir Unix
//! soketi dinler. Kasadan parola kullanan her oturum rastgele bir belirteçle
//! kaydedilir ve `SSH_ASKPASS` olarak uygulamanın kendisiyle başlatılır
//! (bkz. `crate::askpass_helper`). Yardımcı belirteci ve soruyu gönderir;
//! cevap `domain::askpass::AskpassPlan` kurallarıyla verilir: ya kasadaki
//! değer ya da "terminalde sor".
//!
//! `ssh`nin bilinmeyen host anahtarı sorusu (`HostKeyQuestion`) terminal
//! yerine uygulamanın onay penceresine gider (`set_host_key_handler`); cevap
//! yalnızca kullanıcının seçimidir, kasadan verilmez.
//!
//! Terminali olmayan oturumlarda (SFTP, ADR 0011) kasanın cevaplamadığı
//! sorular `set_prompt_handler` ile kurulan pencerede sorulur
//! (`register_without_tty`).
//!
//! Anahtar parolası kasada yoksa ya da kabul edilmediyse ve oturum
//! kaydedileceği yeri bildirdiyse (`learn_passphrase`), soru terminal yerine
//! `set_passphrase_handler` penceresinde sorulur; kullanıcı isterse parola
//! kasaya yazılır (ADR 0008 eki).
//!
//! Güvenlik: soket yalnızca kullanıcıya açık dizindedir, bağlanan sürecin
//! kullanıcı kimliği ayrıca denetlenir; belirteç tahmin edilemez; okunan
//! veri sınırlıdır; hiçbir soru ya da cevap günlüğe yazılmaz.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;

use domain::askpass::{
    AskpassPlan, ENV_NO_TTY, ENV_SOCKET, ENV_TOKEN, HOST_KEY_ACCEPT, HOST_KEY_REJECT,
    HostKeyQuestion, MAX_PROMPT, MAX_TOKEN, REPLY_SECRET, REPLY_TTY,
};
use domain::{CommandLine, ResolvedTarget, Secret};
use gtk::gio::prelude::*;
use gtk::{gio, glib};
use zeroize::Zeroizing;

type Plans = Rc<RefCell<HashMap<String, AskpassPlan>>>;

/// Host anahtarı sorusunu kullanıcıya soran işlev; `true`: kabul.
pub type HostKeyHandler = Rc<dyn Fn(HostKeyQuestion) -> Pin<Box<dyn Future<Output = bool>>>>;
type Handler = Rc<RefCell<Option<HostKeyHandler>>>;
/// Terminalsiz oturumun sorusunu kullanıcıya soran işlev; `None`: vazgeçildi.
pub type PromptHandler = Rc<dyn Fn(String) -> Pin<Box<dyn Future<Output = Option<Secret>>>>>;

/// Pencerede sorulan anahtar parolası.
#[derive(Debug, Clone)]
pub struct PassphraseQuestion {
    /// Oturumun adı (host).
    pub title: String,
    /// Önceki parola (kasadaki ya da az önce girilen) kabul edilmedi.
    pub retry: bool,
    /// Vazgeçilirse terminalde sorulabilir mi (SFTP'de terminal yok).
    pub tty: bool,
}

/// Kullanıcının cevabı: parola ve kasaya kaydedilsin mi.
#[derive(Debug)]
pub struct PassphraseAnswer {
    pub secret: Secret,
    pub remember: bool,
}

/// Anahtar parolasını pencerede soran işlev; `None`: vazgeçildi.
pub type PassphraseHandler =
    Rc<dyn Fn(PassphraseQuestion) -> Pin<Box<dyn Future<Output = Option<PassphraseAnswer>>>>>;

/// Oturumun öğrendiği parolayı nereye yazacağı (pencere kurar: kasa).
pub struct Learner {
    pub title: String,
    pub save: Rc<dyn Fn(Secret)>,
}

impl std::fmt::Debug for Learner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Learner")
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}

/// Soruları yanıtlamak için gereken, oturumdan bağımsız durum.
#[derive(Clone, Default)]
struct Shared {
    plans: Plans,
    host_key: Handler,
    prompt: Rc<RefCell<Option<PromptHandler>>>,
    passphrase: Rc<RefCell<Option<PassphraseHandler>>>,
    /// Belirteç → öğrenilen anahtar parolasının yazılacağı yer.
    learners: Rc<RefCell<HashMap<String, Rc<Learner>>>>,
    /// Terminali olmayan oturumların belirteçleri.
    no_tty: Rc<RefCell<HashSet<String>>>,
}

pub struct AskpassServer {
    path: PathBuf,
    program: PathBuf,
    shared: Shared,
    _service: gio::SocketService,
}

impl std::fmt::Debug for AskpassServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AskpassServer")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl AskpassServer {
    /// Soketi açar. Çalışma dizini yoksa `None`: kasadaki parolalar
    /// kullanılamaz, ssh her zamanki gibi terminalde sorar.
    pub fn start() -> Option<Self> {
        let program = std::env::current_exe().ok()?;
        let dir = store::runtime::process_dir()?;
        let path = dir.join("askpass.sock");
        let _ = store::secure_fs::remove_private(&path);
        let service = gio::SocketService::new();
        let address = gio::UnixSocketAddress::new(&path);
        service
            .add_address(
                &address,
                gio::SocketType::Stream,
                gio::SocketProtocol::Default,
                None::<&glib::Object>,
            )
            .map_err(|e| tracing::warn!("askpass soketi açılamadı: {e}"))
            .ok()?;
        let shared = Shared::default();
        service.connect_incoming(glib::clone!(
            #[strong]
            shared,
            move |_, connection, _| {
                let connection = connection.clone();
                let shared = shared.clone();
                glib::spawn_future_local(async move {
                    if let Err(e) = serve(&connection, &shared).await {
                        tracing::debug!("askpass isteği yanıtlanamadı: {e}");
                    }
                    let _ = connection.close_future(glib::Priority::DEFAULT).await;
                });
                true
            }
        ));
        service.start();
        Some(Self {
            path,
            program,
            shared,
            _service: service,
        })
    }

    /// Host anahtarı sorularını soracak işlev (pencere kurar).
    pub fn set_host_key_handler(&self, handler: HostKeyHandler) {
        self.shared.host_key.replace(Some(handler));
    }

    /// Terminalsiz oturumların sorularını soracak işlev (pencere kurar).
    pub fn set_prompt_handler(&self, handler: PromptHandler) {
        self.shared.prompt.replace(Some(handler));
    }

    /// Anahtar parolası sorusunu soracak işlev (pencere kurar).
    pub fn set_passphrase_handler(&self, handler: PassphraseHandler) {
        self.shared.passphrase.replace(Some(handler));
    }

    /// Oturumun planı `learn_passphrase` içeriyorsa: pencerede girilen
    /// parolanın (kullanıcı isterse) yazılacağı yer.
    pub fn set_learner(&self, token: &str, learner: Learner) {
        self.shared
            .learners
            .borrow_mut()
            .insert(token.to_string(), Rc::new(learner));
    }

    /// Terminali olmayan oturumu kaydeder: kasanın cevaplamadığı sorular
    /// pencerede sorulur, yardımcı terminale düşmez.
    pub fn register_without_tty(&self, plan: AskpassPlan) -> (Vec<String>, String) {
        let (mut env, token) = self.register(plan);
        env.push(format!("{ENV_NO_TTY}=1"));
        self.shared.no_tty.borrow_mut().insert(token.clone());
        (env, token)
    }

    /// Oturumu kaydeder; oturumun ortam değişkenlerini (`KEY=değer`) ve
    /// belirteci döner.
    pub fn register(&self, plan: AskpassPlan) -> (Vec<String>, String) {
        let token = format!(
            "{}{}",
            glib::uuid_string_random().replace('-', ""),
            glib::uuid_string_random().replace('-', "")
        );
        self.shared.plans.borrow_mut().insert(token.clone(), plan);
        let env = vec![
            format!("SSH_ASKPASS={}", self.program.display()),
            "SSH_ASKPASS_REQUIRE=force".to_string(),
            format!("{ENV_SOCKET}={}", self.path.display()),
            format!("{ENV_TOKEN}={token}"),
        ];
        (env, token)
    }

    /// Yeniden bağlanırken cevaplar bir kez daha verilebilsin.
    pub fn rearm(&self, token: &str) {
        if let Some(plan) = self.shared.plans.borrow_mut().get_mut(token) {
            plan.rearm();
        }
    }

    /// Sekme kapandı: belirteç geçersiz olur, parolalar bellekten silinir.
    pub fn unregister(&self, token: &str) {
        self.shared.plans.borrow_mut().remove(token);
        self.shared.no_tty.borrow_mut().remove(token);
        self.shared.learners.borrow_mut().remove(token);
    }
}

async fn serve(connection: &gio::SocketConnection, shared: &Shared) -> Result<(), String> {
    let plans = &shared.plans;
    let uid = connection
        .socket()
        .credentials()
        .and_then(|c| c.unix_user())
        .map_err(|e| e.to_string())?;
    if uid != rustix::process::getuid().as_raw() {
        return Err("başka kullanıcı".into());
    }
    let request = read_all(connection, MAX_TOKEN + 1 + MAX_PROMPT).await?;
    let text = std::str::from_utf8(&request).map_err(|_| "UTF-8 değil")?;
    let (token, prompt) = text.split_once('\n').ok_or("biçim")?;
    if !plans.borrow().contains_key(token) {
        return Err("bilinmeyen belirteç".into());
    }
    let handler = shared.host_key.borrow().clone();
    let reply = match (HostKeyQuestion::parse(prompt), handler) {
        (Some(question), Some(handler)) => {
            let accepted = handler(question).await;
            // Pencere açıkken sekme kapandıysa cevap verilmez.
            if !plans.borrow().contains_key(token) {
                return Err("oturum kapandı".into());
            }
            let answer = if accepted {
                HOST_KEY_ACCEPT
            } else {
                HOST_KEY_REJECT
            };
            let mut v = vec![REPLY_SECRET];
            v.extend_from_slice(answer.as_bytes());
            Zeroizing::new(v)
        }
        _ => {
            let answer = plans
                .borrow_mut()
                .get_mut(token)
                .ok_or("bilinmeyen belirteç")?
                .answer(prompt);
            let no_tty = shared.no_tty.borrow().contains(token);
            let learn = match answer {
                Some(_) => None,
                None => plans
                    .borrow_mut()
                    .get_mut(token)
                    .and_then(|plan| plan.learn_attempt(prompt)),
            };
            let learner = shared.learners.borrow().get(token).cloned();
            let handler = shared.passphrase.borrow().clone();
            let answer = match (answer, learn, learner, handler) {
                (Some(secret), ..) => Some(secret),
                // Anahtar parolası pencerede; istenirse kasaya yazılır.
                (None, Some(prior), Some(learner), Some(handler)) => {
                    let question = PassphraseQuestion {
                        title: learner.title.clone(),
                        retry: prior > 0,
                        tty: !no_tty,
                    };
                    let reply = handler(question).await;
                    match (reply, plans.borrow_mut().get_mut(token)) {
                        (Some(reply), Some(plan)) => {
                            if reply.remember {
                                (learner.save)(reply.secret.clone());
                            }
                            plan.remember_passphrase(reply.secret.clone());
                            Some(reply.secret)
                        }
                        _ => None,
                    }
                }
                (None, ..) if no_tty => {
                    let handler = shared.prompt.borrow().clone();
                    match handler {
                        Some(handler) => handler(prompt.to_string()).await,
                        None => None,
                    }
                }
                _ => None,
            };
            if !plans.borrow().contains_key(token) {
                return Err("oturum kapandı".into());
            }
            Zeroizing::new(match answer {
                Some(secret) => {
                    let mut v = vec![REPLY_SECRET];
                    v.extend_from_slice(secret.expose().as_bytes());
                    v
                }
                None => vec![REPLY_TTY],
            })
        }
    };
    connection
        .output_stream()
        .write_all_future(reply.to_vec(), glib::Priority::DEFAULT)
        .await
        .map_err(|(_, e)| e.to_string())?;
    Ok(())
}

/// Karşı taraf yazmayı bitirene kadar en fazla `limit` bayt okur.
async fn read_all(connection: &gio::SocketConnection, limit: usize) -> Result<Vec<u8>, String> {
    let input = connection.input_stream();
    let mut buf = Vec::new();
    loop {
        let bytes = input
            .read_bytes_future(4096, glib::Priority::DEFAULT)
            .await
            .map_err(|e| e.to_string())?;
        if bytes.is_empty() {
            return Ok(buf);
        }
        buf.extend_from_slice(&bytes);
        if buf.len() > limit {
            return Err("istek çok büyük".into());
        }
    }
}

/// `ssh -G` ile parola sorusunun hedefini (kullanıcı, host) çözer. Ağa
/// çıkmaz; yalnızca `~/.ssh/config` uygulanır.
pub async fn resolve_target(command: &CommandLine) -> Option<ResolvedTarget> {
    let argv: Vec<&std::ffi::OsStr> = command.argv().iter().map(std::ffi::OsStr::new).collect();
    let process = gio::Subprocess::newv(
        &argv,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .ok()?;
    let (stdout, _) = process.communicate_utf8_future(None).await.ok()?;
    ResolvedTarget::parse(stdout.as_deref()?)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    use domain::Secret;

    use super::*;

    fn ask(path: &std::path::Path, token: &str, prompt: &str) -> Vec<u8> {
        let mut s = UnixStream::connect(path).unwrap();
        s.write_all(format!("{token}\n{prompt}").as_bytes())
            .unwrap();
        s.shutdown(std::net::Shutdown::Write).unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).unwrap();
        out
    }

    #[test]
    fn server_answers_by_plan() {
        if std::env::var_os("XDG_RUNTIME_DIR").is_none() {
            return;
        }
        let _guard = crate::model::MAIN_CONTEXT_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ctx = glib::MainContext::default();
        let server = AskpassServer::start().unwrap();
        let plan = AskpassPlan::default().with_password("root", "web", Secret::new("pw"));
        let (env, token) = server.register(plan);
        assert!(env.iter().any(|e| e == "SSH_ASKPASS_REQUIRE=force"));
        let path = server.path.clone();
        let worker = std::thread::spawn(move || {
            [
                ask(&path, &token, "root@web's password: "),
                ask(&path, &token, "root@web's password: "),
                ask(&path, "yanlis-belirtec", "root@web's password: "),
                ask(
                    &path,
                    &token,
                    "Are you sure you want to continue connecting?",
                ),
            ]
        });
        // Sunucu ana döngüde çalışır; işçi bitene kadar döngüyü çevir.
        while !worker.is_finished() {
            ctx.iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let [first, second, bad_token, question] = worker.join().unwrap();
        assert_eq!(first, b"Spw");
        // Bir kez verilir; ikinci deneme kullanıcıya sorulur.
        assert_eq!(second, b"T");
        // Bilinmeyen belirtece hiçbir şey dönmez (bağlantı kapanır).
        assert!(bad_token.is_empty());
        assert_eq!(question, b"T");
    }
}
