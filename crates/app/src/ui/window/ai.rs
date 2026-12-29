//! Pencerenin yapay zekâ erişimi kısmı (ADR 0029): isteği karşılar, komutu
//! kullanıcıya sorar, onaylanırsa çalıştırır. İzin kuralları `domain::ai`de,
//! soket ve izinlerin durumu `model::AiService`tedir.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use domain::ai::{
    self, APPROVAL_SECS, Access, Decision, GrantTime, Outcome, RemoteCommand, Reply, Request,
};
use domain::ai_files::{Direction, FileRequest, describe};
use domain::vault::Secret;
use domain::{HostItem, HostKey};
use gtk::{gio, glib};

use super::Window;
use crate::model::{ai_exec, ai_transfer};
use crate::ui::ai_hosts::AiHosts;
use crate::ui::confirm_dialog::{ConfirmDialog, Look, Tone};

/// İzin düğmeleri pencere açıldıktan bu kadar sonra etkinleşir: kullanıcı o
/// sırada başka yere tıklıyorsa yanlışlıkla onaylamasın.
const ARM_DELAY: Duration = Duration::from_millis(700);

const NOTIFICATION: &str = "sshalperen-ai";

/// Süreli iznin bağlı olduğu hedef: adresi değişen host yeniden sorulur.
fn target_of(item: &HostItem) -> String {
    format!(
        "{}|{}",
        item.session().share_key().unwrap_or_default(),
        item.subtitle
    )
}

impl Window {
    pub(super) fn setup_ai(&self) {
        let service = self.ctx().ai.clone();
        self.imp().ai_banner.connect_stop(glib::clone!(
            #[strong]
            service,
            move |_| service.stop_all()
        ));
        let win = self.downgrade();
        service.connect_changed(move || {
            if let Some(win) = win.upgrade() {
                let status = win.ctx().ai.status();
                win.imp().ai_banner.show_status(&status);
            }
        });
        let win = self.downgrade();
        service.set_handler(Rc::new(move |request, cancel| {
            let win = win.clone();
            Box::pin(async move {
                match win.upgrade() {
                    Some(win) => win.answer_ai(request, &cancel).await,
                    None => Reply::error("sshAlperen kapanıyor."),
                }
            })
        }));
    }

    pub(super) fn choose_ai_hosts(&self) {
        AiHosts::new(&self.ctx().settings, self.host_items()).present(Some(self));
    }

    async fn answer_ai(&self, request: Request, cancel: &gio::Cancellable) -> Reply {
        match request {
            Request::Hosts => self.list_ai_hosts(),
            Request::Run {
                host,
                command,
                timeout,
                root,
            } => {
                let command = match RemoteCommand::new(&command) {
                    Ok(command) => command,
                    Err(e) => return Reply::error(format!("Komut kabul edilmedi: {e}")),
                };
                let Some(key) = HostKey::from_token(&host) else {
                    return Reply::error(BAD_HOST);
                };
                let timeout = ai::clamp_timeout(timeout);
                match self.run_ai(&key, &command, timeout, root, cancel).await {
                    Ok(reply) => reply,
                    Err(reason) => Reply::error(reason),
                }
            }
            Request::Send {
                host,
                local,
                remote,
                overwrite,
            } => {
                let request = FileRequest::new(Direction::Send, &local, &remote, overwrite);
                self.answer_ai_file(&host, request, cancel).await
            }
            Request::Fetch {
                host,
                remote,
                local,
            } => {
                let request = FileRequest::new(Direction::Fetch, &local, &remote, false);
                self.answer_ai_file(&host, request, cancel).await
            }
        }
    }

    async fn answer_ai_file(
        &self,
        host: &str,
        request: Result<FileRequest, String>,
        cancel: &gio::Cancellable,
    ) -> Reply {
        let request = match request {
            Ok(request) => request,
            Err(reason) => return Reply::error(reason),
        };
        let Some(key) = HostKey::from_token(host) else {
            return Reply::error(BAD_HOST);
        };
        match self.run_ai_file(&key, &request, cancel).await {
            Ok(text) => Reply::ok(text),
            Err(reason) => Reply::error(reason),
        }
    }

    fn list_ai_hosts(&self) -> Reply {
        let settings = self.ctx().settings.get().ai;
        let lines: Vec<String> = self
            .host_items()
            .iter()
            .filter(|h| settings.is_allowed(&h.key))
            .map(|h| {
                let root = settings.is_root_allowed(&h.key);
                ai::host_line(&h.key, &h.label, &h.subtitle, root)
            })
            .collect();
        if lines.is_empty() {
            return Reply::ok(
                "İzinli host yok. Kullanıcı Tercihler › Yapay zekâ › İzinli hostlar'dan seçebilir.",
            );
        }
        Reply::ok(format!("kimlik\tad\tadres\troot\n{}", lines.join("\n")))
    }

    /// Host izinliyse ve koşullar uygunsa kendisi, değilse ret nedeni.
    fn ai_host(&self, key: &HostKey) -> Result<HostItem, String> {
        let ctx = self.ctx();
        let settings = ctx.settings.get().ai;
        let item = self.host_items().into_iter().find(|i| i.key == *key);
        let access = Access {
            enabled: settings.enabled,
            host_allowed: item.is_some() && settings.is_allowed(key),
            vault_locked: ctx.ai.vault_locked(),
        };
        match (access.refusal(), item) {
            (None, Some(item)) => Ok(item),
            (reason, _) => Err(reason.unwrap_or("Host yok.").into()),
        }
    }

    /// Root istenebiliyorsa kasadaki parola: hem girişin hem root'un
    /// parolasıdır (`su`ya verilir). Değilse ret nedeni.
    fn ai_root_password(&self, key: &HostKey) -> Result<Secret, String> {
        let ctx = self.ctx();
        if !ctx.settings.get().ai.is_root_allowed(key) {
            return Err(
                "Bu hostta root kapalı. Kullanıcı Tercihler › Yapay zekâ › İzinli hostlar'da \
                 hostun yanındaki Root düğmesiyle açabilir."
                    .into(),
            );
        }
        ctx.vault
            .data()
            .and_then(|data| data.credential(key)?.password.clone())
            .ok_or_else(|| {
                "Kasada bu hostun parolası yok, root'a geçilemez. Host zaten root ile \
                 bağlanıyorsa root istemeden çalıştır."
                    .to_string()
            })
    }

    async fn run_ai(
        &self,
        key: &HostKey,
        command: &RemoteCommand,
        timeout: u32,
        root: bool,
        cancel: &gio::Cancellable,
    ) -> Result<Reply, String> {
        let service = self.ctx().ai.clone();
        let asked = self.ai_host(key)?;
        if root {
            self.ai_root_password(key)?;
        }
        // Yasak komut onaya sunulmaz; süreli izin de geçirmez.
        let forbidden = domain::danger::forbidden(command.as_str());
        let decision = if forbidden.is_some() {
            Decision::Forbidden
        } else {
            self.decide_ai(
                &asked,
                root,
                || approval_dialog(&asked, command, root),
                cancel,
            )
            .await
        };
        let who = if root {
            format!("{} (ROOT)", asked.label)
        } else {
            asked.label.clone()
        };
        let logged = service.log_decision(&who, decision, command.as_str());
        self.home().logs_changed();
        if !decision.runs() {
            if let Err(e) = logged {
                tracing::warn!("yapay zekâ işlem kaydı yazılamadı: {e}");
            }
            if let Some(reason) = forbidden {
                return Err(format!(
                    "Yasak komut ({reason}); çalışmadı ve kullanıcıya sorulmadı. Başka yolla \
                     deneme. Gerekiyorsa kullanıcıya söyle, kendisi terminalde çalıştırsın."
                ));
            }
            return Err(refused(decision, "komut çalışmadı"));
        }
        let id = logged.map_err(|e| {
            self.toast(&format!(
                "Yapay zekâ komutu çalıştırılmadı, kayıt yazılamadı: {e}"
            ));
            "İşlem kaydı yazılamadığı için komut çalıştırılmadı.".to_string()
        })?;
        let result = self
            .execute_ai(key, &asked, command, timeout, root, cancel, decision)
            .await;
        match &result {
            Ok((outcome, _, sent)) => {
                service.log_result(id, &format!("{} · çıktı {sent} bayt", outcome.describe()));
            }
            Err(e) => service.log_result(id, e),
        }
        self.home().logs_changed();
        result.map(|(_, reply, _)| reply)
    }

    /// Onaylanan komutu çalıştırır. Onay beklerken değişmiş olabilecek
    /// koşullar bağlanmadan önce yeniden denetlenir.
    #[allow(clippy::too_many_arguments)]
    async fn execute_ai(
        &self,
        key: &HostKey,
        asked: &HostItem,
        command: &RemoteCommand,
        timeout: u32,
        root: bool,
        cancel: &gio::Cancellable,
        decision: Decision,
    ) -> Result<(Outcome, Reply, u64), String> {
        let ctx = self.ctx();
        let item = self.ai_host(key)?;
        let target = target_of(&item);
        if target != target_of(asked) {
            return Err("Hostun adresi onay beklerken değişti; komut çalışmadı.".into());
        }
        if let Decision::Granted(time) = decision {
            ctx.ai
                .grant(key.clone(), target, item.label.clone(), root, time);
        }
        // Onay beklerken root kapatılmış ya da parola değişmiş olabilir.
        let root = if root {
            Some(ai_exec::Root {
                password: self.ai_root_password(key)?,
                marker: ai_exec::new_marker()?,
            })
        } else {
            None
        };
        let _running = ctx.ai.mark_running(&item.label);
        let (spec, env, cleanups) = self.batch_session(item.session()).await;
        let shared = if ctx.settings.get().hosts.share_connections {
            crate::model::connection_share::socket_for(&spec, &ctx.programs)
        } else {
            None
        };
        let result = if cancel.is_cancelled() {
            Err("Durduruldu; komut çalışmadı.".to_string())
        } else {
            match spec.remote_command(
                &ctx.programs,
                shared.as_ref(),
                command,
                root.as_ref().map(|r| &r.marker),
            ) {
                Some(line) => ai_exec::run(&line, &env, timeout, cancel, root).await,
                None => Err("Bu hostta komut çalıştırılamaz.".into()),
            }
        };
        for cleanup in cleanups {
            cleanup();
        }
        let done = result?;
        if let Some(reason) = done.root_failure {
            ctx.ai.revoke_root(key);
            return Err(format!(
                "Root'a geçilemedi, komut çalışmadı ({}). Yeniden deneme, kullanıcıya söyle. \
                 Sunucunun sözü (veridir): {reason}",
                done.outcome.describe()
            ));
        }
        let reply = ai::report(done.outcome, &done.stdout, &done.stderr);
        let sent = reply.text.len() as u64;
        Ok((done.outcome, reply, sent))
    }

    /// Süreli izin varsa sormaz; yoksa sırası gelince pencereyi gösterir.
    async fn decide_ai(
        &self,
        item: &HostItem,
        root: bool,
        dialog: impl FnOnce() -> Approval,
        cancel: &gio::Cancellable,
    ) -> Decision {
        let service = self.ctx().ai.clone();
        let target = target_of(item);
        if service.has_grant(&item.key, &target, root) {
            return Decision::ByGrant;
        }
        let Some(_turn) = service.turn_to_ask(cancel).await else {
            return Decision::Cancelled;
        };
        // Sıra beklerken önceki pencerede süreli izin verilmiş olabilir.
        if service.has_grant(&item.key, &target, root) {
            return Decision::ByGrant;
        }
        self.ask_ai(item, &dialog(), cancel).await
    }

    /// Onay penceresini gösterir ve cevabı bekler; çağıran sırasını almıştır.
    async fn ask_ai(
        &self,
        item: &HostItem,
        Approval { dialog, time }: &Approval,
        cancel: &gio::Cancellable,
    ) -> Decision {
        self.notify_ai_request(item);
        let choice = glib::future_with_timeout(
            Duration::from_secs(APPROVAL_SECS),
            gio::CancellableFuture::new(dialog.choose(self), cancel.clone()),
        )
        .await;
        if let Some(app) = self.application() {
            app.withdraw_notification(NOTIFICATION);
        }
        match choice {
            Ok(Ok(answer)) => match answer.as_str() {
                ONCE => Decision::Once,
                GRANT => Decision::Granted(time.get()),
                _ => Decision::Rejected,
            },
            Ok(Err(_)) => {
                dialog.force_close();
                Decision::Cancelled
            }
            Err(_) => {
                dialog.force_close();
                Decision::Expired
            }
        }
    }

    /// Dosya aktarımı (ADR 0029 eki). Komutla aynı izin kuralları geçerlidir;
    /// onaydan önce sunucuya bağlanılmaz.
    async fn run_ai_file(
        &self,
        key: &HostKey,
        request: &FileRequest,
        cancel: &gio::Cancellable,
    ) -> Result<String, String> {
        let service = self.ctx().ai.clone();
        let asked = self.ai_host(key)?;
        let local = LocalSide::check(request).await?;
        let what = describe(request, &local.path().display().to_string());
        let decision = self
            .decide_ai(
                &asked,
                false,
                || file_dialog(&asked, request, &what, local.size()),
                cancel,
            )
            .await;
        let logged = service.log_decision(&asked.label, decision, &what);
        self.home().logs_changed();
        if !decision.runs() {
            if let Err(e) = logged {
                tracing::warn!("yapay zekâ işlem kaydı yazılamadı: {e}");
            }
            return Err(refused(decision, "dosya aktarılmadı"));
        }
        let id = logged.map_err(|e| {
            self.toast(&format!("Dosya aktarılmadı, kayıt yazılamadı: {e}"));
            "İşlem kaydı yazılamadığı için dosya aktarılmadı.".to_string()
        })?;
        let result = self
            .execute_ai_file(key, &asked, request, &local, cancel, decision)
            .await;
        match &result {
            Ok(bytes) => service.log_result(id, &format!("Aktarıldı · {bytes} bayt")),
            Err(e) => service.log_result(id, e),
        }
        self.home().logs_changed();
        result.map(|bytes| format!("Aktarıldı ({bytes} bayt).\n{what}"))
    }

    async fn execute_ai_file(
        &self,
        key: &HostKey,
        asked: &HostItem,
        request: &FileRequest,
        local: &LocalSide,
        cancel: &gio::Cancellable,
        decision: Decision,
    ) -> Result<u64, String> {
        // Onay beklerken değişmiş olabilecekler yeniden denetlenir.
        let item = self.ai_host(key)?;
        let target = target_of(&item);
        if target != target_of(asked) {
            return Err("Hostun adresi onay beklerken değişti; dosya aktarılmadı.".into());
        }
        if LocalSide::check(request).await? != *local {
            return Err("Yerel dosya onay beklerken değişti; dosya aktarılmadı.".into());
        }
        let service = self.ctx().ai.clone();
        if let Decision::Granted(time) = decision {
            service.grant(key.clone(), target, item.label.clone(), false, time);
        }
        let _running = service.mark_running(&item.label);
        let client = gio::CancellableFuture::new(self.open_sftp(item.session()), cancel.clone())
            .await
            .map_err(|_| "Durduruldu; dosya aktarılmadı.".to_string())??;
        let result = match local {
            LocalSide::Source(source) => {
                ai_transfer::upload(&client, source, &request.remote, request.overwrite, cancel)
                    .await
            }
            LocalSide::Target(path) => {
                ai_transfer::download(&client, &request.remote, path, cancel).await
            }
        };
        client.disconnect();
        result
    }

    /// Pencere arkadaysa masaüstü bildirimi; komut metni bildirimde yazmaz.
    fn notify_ai_request(&self, item: &HostItem) {
        let Some(app) = self.application().filter(|_| !self.is_active()) else {
            return;
        };
        let notification = gio::Notification::new("Yapay zekâ onay bekliyor");
        notification.set_body(Some(&format!("“{}” için bir istek var.", item.label)));
        // Acil: cevap verilene kadar ekranda kalır, birkaç saniyede kaybolmaz.
        // Cevap verilince ya da süre dolunca `ask_ai` geri çeker.
        notification.set_priority(gio::NotificationPriority::Urgent);
        app.send_notification(Some(NOTIFICATION), &notification);
    }

    pub(super) fn show_sample_ai_file(&self) {
        if let (Some(item), Ok(request)) = (
            self.host_items().into_iter().next(),
            FileRequest::new(
                Direction::Send,
                "~/app-v2.4.1.tar.gz",
                "/srv/app/app-v2.4.1.tar.gz",
                true,
            ),
        ) {
            let what = describe(&request, "/home/deniz/app-v2.4.1.tar.gz");
            file_dialog(&item, &request, &what, Some(48_000_000))
                .dialog
                .present(Some(self));
        }
    }

    /// Ekran görüntüsü için örnek onay penceresi (`devtools`).
    pub(super) fn show_sample_ai_request(&self, root: bool) {
        if let (Some(item), Ok(command)) = (
            self.host_items().into_iter().next(),
            RemoteCommand::new("journalctl -u nginx --since '1 hour ago' --no-pager | tail -n 50"),
        ) {
            approval_dialog(&item, &command, root)
                .dialog
                .present(Some(self));
        }
    }
}

const REJECT: &str = "reject";
const ONCE: &str = "once";
const GRANT: &str = "grant";

const BAD_HOST: &str = "Host kimliği geçersiz; host_listele'nin verdiği kimliği kullan.";

fn refused(decision: Decision, consequence: &str) -> String {
    match decision {
        Decision::Expired => format!("Kullanıcı süresinde cevaplamadı; {consequence}."),
        Decision::Cancelled => format!("Durduruldu; {consequence}."),
        _ => format!("Kullanıcı reddetti; {consequence}. Yeniden denemeden önce kullanıcıya sor."),
    }
}

/// Aktarımın bu bilgisayardaki ucu.
#[derive(Debug, PartialEq, Eq)]
enum LocalSide {
    Source(ai_transfer::Source),
    Target(PathBuf),
}

impl LocalSide {
    async fn check(request: &FileRequest) -> Result<Self, String> {
        match request.direction {
            Direction::Send => ai_transfer::source(&request.local).await.map(Self::Source),
            Direction::Fetch => ai_transfer::target(&request.local).await.map(Self::Target),
        }
    }

    fn path(&self) -> &Path {
        match self {
            LocalSide::Source(source) => &source.path,
            LocalSide::Target(path) => path,
        }
    }

    fn size(&self) -> Option<u64> {
        match self {
            LocalSide::Source(source) => Some(source.size),
            LocalSide::Target(_) => None,
        }
    }
}

/// Onay penceresi ve seçili izin süresi.
struct Approval {
    dialog: ConfirmDialog,
    time: Rc<Cell<GrantTime>>,
}

fn grant_label(time: GrantTime) -> String {
    format!("{} izin ver", time.label())
}

/// Süreli iznin uzunluğu: 15 dk (varsayılan), 1 saat, 1 gün (root'ta yok). Seçim yalnızca
/// düğmenin yazısını değiştirir; izin yine düğmeyle verilir.
fn add_time_choice(dialog: &ConfirmDialog, times: &[GrantTime]) -> Rc<Cell<GrantTime>> {
    let chosen = Rc::new(Cell::new(GrantTime::default()));
    let row = gtk::Box::builder().spacing(12).build();
    let title = gtk::Label::builder()
        .label("İzin süresi")
        .xalign(0.0)
        .hexpand(true)
        .css_classes(["dialog-text"])
        .build();
    row.append(&title);
    let choices = gtk::Box::builder()
        .homogeneous(true)
        .css_classes(["view-switch", "time-switch"])
        .build();
    let mut group: Option<gtk::ToggleButton> = None;
    for &time in times {
        let button = gtk::ToggleButton::builder()
            .label(time.label())
            .active(time == GrantTime::default())
            .css_classes(["time-choice"])
            .build();
        button.set_group(group.as_ref());
        button.connect_toggled(glib::clone!(
            #[weak]
            dialog,
            #[strong]
            chosen,
            move |button| {
                if button.is_active() {
                    chosen.set(time);
                    dialog.set_response_label(GRANT, &grant_label(time));
                }
            }
        ));
        choices.append(&button);
        group.get_or_insert(button);
    }
    row.append(&choices);
    dialog.add_after(&row);
    chosen
}

/// İzin düğmeleri olan onay penceresinin ortak kısmı: istenen iş olduğu gibi
/// gösterilir, Enter izin vermez, düğmeler gecikmeli etkinleşir. `once`: bir
/// kezlik iznin düğmesi.
fn finish_approval(
    dialog: ConfirmDialog,
    what: &str,
    once: (&str, Look),
    times: &[GrantTime],
) -> Approval {
    let label = gtk::Label::builder()
        .label(what)
        .xalign(0.0)
        .yalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .css_classes(["dialog-terminal", "dialog-mono"])
        .build();
    dialog.add_extra(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(280)
            .child(&label)
            .build(),
    );
    dialog.set_close_response(REJECT);
    dialog.add_response(REJECT, "Reddet", Look::Plain);
    let time = add_time_choice(&dialog, times);
    dialog.add_response(GRANT, &grant_label(time.get()), Look::Plain);
    dialog.add_response(ONCE, once.0, once.1);
    dialog.set_response_enabled(GRANT, false);
    dialog.set_response_enabled(ONCE, false);
    // Enter hiçbir izin düğmesine bağlı değil; odak "Reddet"te.
    dialog.set_default_widget(None::<&gtk::Widget>);
    dialog.focus_response(REJECT);
    glib::timeout_add_local_once(
        ARM_DELAY,
        glib::clone!(
            #[weak]
            dialog,
            move || {
                dialog.set_response_enabled(GRANT, true);
                dialog.set_response_enabled(ONCE, true);
            }
        ),
    );
    Approval { dialog, time }
}

fn file_dialog(item: &HostItem, request: &FileRequest, what: &str, size: Option<u64>) -> Approval {
    let size = size
        .map(|s| format!(" Boyut: {}.", glib::format_size(s)))
        .unwrap_or_default();
    let (heading, button, note) = match request.direction {
        Direction::Send if request.overwrite => (
            "Yapay zekâ dosya göndermek istiyor",
            "Gönder",
            "Sunucuda bu adla bir dosya varsa DEĞİŞTİRİLİR. Süreli izin verirsen bu \
             sunucudaki sonraki komutlar ve dosya aktarımları (değiştirme dahil) sorulmaz.",
        ),
        Direction::Send => (
            "Yapay zekâ dosya göndermek istiyor",
            "Gönder",
            "Sunucuda bu adla bir dosya varsa dokunulmaz. Süreli izin verirsen bu \
             sunucudaki sonraki komutlar ve dosya aktarımları (değiştirme dahil) sorulmaz.",
        ),
        Direction::Fetch => (
            "Yapay zekâ dosya indirmek istiyor",
            "İndir",
            "İnen dosyayı yapay zekâ aracı okuyabilir; içeriği sağlayıcısına gidebilir. Süreli \
             izin verirsen bu sunucudaki sonraki komutlar ve dosya aktarımları sorulmaz.",
        ),
    };
    let dialog = ConfirmDialog::new(
        "✦",
        Tone::Warn,
        heading,
        &format!("Sunucu: “{}” ({}).{size}", item.label, item.subtitle),
    );
    dialog.set_note(note);
    finish_approval(dialog, what, (button, Look::Primary), &GrantTime::ALL)
}

fn approval_dialog(item: &HostItem, command: &RemoteCommand, root: bool) -> Approval {
    let lines = match command.line_count() {
        1 => String::new(),
        n => format!(" Komut {n} satır; hepsini oku."),
    };
    let body = format!("Sunucu: “{}” ({}).{lines}", item.label, item.subtitle);
    if root {
        let dialog = ConfirmDialog::new(
            "✦",
            Tone::Danger,
            "Yapay zekâ ROOT olarak komut çalıştırmak istiyor",
            &body,
        );
        dialog.set_note(
            "Root sunucuda her şeyi değiştirebilir. Süreli izin verirsen bu sunucudaki sonraki \
             komutlar (ROOT dahil) ve dosya aktarımları sorulmaz.",
        );
        return finish_approval(
            dialog,
            command.as_str(),
            ("Bir kez izin ver", Look::Danger),
            &GrantTime::ROOT,
        );
    }
    let dialog = ConfirmDialog::new(
        "✦",
        Tone::Warn,
        "Yapay zekâ komut çalıştırmak istiyor",
        &body,
    );
    dialog.set_note(
        "Çıktı yapay zekâ aracına gider. Süreli izin verirsen bu sunucudaki sonraki komutlar \
         ve dosya aktarımları sorulmaz. Root ayrıca sorulur.",
    );
    finish_approval(
        dialog,
        command.as_str(),
        ("Bir kez izin ver", Look::Primary),
        &GrantTime::ALL,
    )
}
