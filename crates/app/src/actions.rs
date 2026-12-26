//! Pencere eylemlerinin ve kısayollarının tek kaydı.
//!
//! Yeni bir eylem: buraya ad + kısayol ekle, davranışı `ui/window.rs` içindeki
//! `setup_actions`a yaz. Kısayollar Ctrl+Shift ile başlar: Ctrl+K, Ctrl+W,
//! Ctrl+C gibi tuşlar terminalde çalışan programlara (bash, vim…) aittir.

/// Pencere (`win.`) eylem adları.
pub mod win {
    pub const SEARCH: &str = "search";
    pub const LOCAL_TAB: &str = "local-tab";
    /// Bölünmüş sekmede odaktaki bölmeyi, değilse sekmeyi kapatır.
    pub const CLOSE_TAB: &str = "close-tab";
    /// Odaktaki oturumu sağdaki yeni bölmede yeniden açar.
    pub const SPLIT_RIGHT: &str = "split-right";
    /// Odaktaki oturumu alttaki yeni bölmede yeniden açar.
    pub const SPLIT_DOWN: &str = "split-down";
    /// Odaktaki bölmeyi kendi sekmesine taşır.
    pub const DETACH_PANE: &str = "detach-pane";
    /// Odağı komşu bölmeye taşır. Hedef: `left`, `right`, `up`, `down`.
    pub const FOCUS_PANE: &str = "focus-pane";
    pub const RECONNECT: &str = "reconnect";
    pub const COPY: &str = "copy";
    pub const PASTE: &str = "paste";
    pub const RELOAD_HOSTS: &str = "reload-hosts";
    pub const PREFERENCES: &str = "preferences";
    /// Tercihleri "Kasa" bölümünde açar (Anahtarlık'taki kasa menüsü).
    pub const PREFERENCES_VAULT: &str = "preferences-vault";
    /// Yapay zekânın kullanabileceği hostların seçimi (ADR 0029).
    pub const AI_HOSTS: &str = "ai-hosts";
    pub const NEW_HOST: &str = "new-host";
    /// Anahtarı sunucuya yükler: host sorulur (ADR 0020). Hedef: anahtar kimliği.
    pub const INSTALL_KEY: &str = "install-key";
    /// Anahtarlık ekranını açar.
    pub const KEYCHAIN: &str = "keychain";
    /// Hedef: host kimliği (`HostKey::token`, ör. `c:web`, `s:3`).
    pub const EDIT_HOST: &str = "edit-host";
    /// SFTP sekmesinde sağ panelde hostu açar. Hedef: host kimliği.
    pub const OPEN_SFTP: &str = "open-sftp";
    /// Odaktaki oturumun çıktısını (geçmiş + ekran) metin dosyasına kaydeder (ADR 0021).
    pub const SAVE_OUTPUT: &str = "save-output";
    /// Odaktaki oturumun sürekli, zaman damgalı kaydını açar/kapatır.
    pub const RECORD_OUTPUT: &str = "record-output";
    /// GitHub'a son sürümü sorar (ADR 0012).
    pub const CHECK_UPDATES: &str = "check-updates";
    /// Başlıktaki parçacık menüsünü açar (ADR 0015).
    pub const SNIPPETS: &str = "snippets";
    pub const MANAGE_SNIPPETS: &str = "manage-snippets";
    /// Uygulamada kayıtlı hostları dosyaya yazar / dosyadan ekler (ADR 0025).
    pub const EXPORT_HOSTS: &str = "export-hosts";
    pub const IMPORT_HOSTS: &str = "import-hosts";
    /// Odaktaki bölmeye (sekmeye) ad verir.
    pub const RENAME_TAB: &str = "rename-tab";
    /// Odaktaki bölmede "Terminalde bul" çubuğu.
    pub const FIND: &str = "find";
    /// Terminal yazı boyutu (tüm bölmeler; saklanmaz).
    pub const ZOOM_IN: &str = "zoom-in";
    pub const ZOOM_OUT: &str = "zoom-out";
    pub const ZOOM_RESET: &str = "zoom-reset";
    /// Hostlar sekmesinde "Oturum kayıtları" ekranını açar (ADR 0024).
    pub const SHOW_LOGS: &str = "show-logs";
    /// Seçili sekmede yazılanları tüm bölmelere gönderir (durumlu, `b`).
    pub const BROADCAST: &str = "broadcast";
    /// Yazılanları tüm sekmelerdeki oturumlara gönderir (durumlu, `b`; ADR 0015 eki).
    pub const BROADCAST_ALL: &str = "broadcast-all";
    /// Önceki açılışta açık olan oturumları yeniden açar (ADR 0016).
    pub const RESTORE_SESSIONS: &str = "restore-sessions";
    /// Klavye kısayolları penceresi (`SHORTCUTS`ten kurulur).
    pub const SHOW_SHORTCUTS: &str = "show-shortcuts";
    /// Uygulama hakkında penceresi.
    pub const ABOUT: &str = "about";
}

#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    pub action: &'static str,
    pub accels: &'static [&'static str],
    /// Klavye kısayolları penceresindeki bölüm ve açıklama.
    pub section: &'static str,
    pub title: &'static str,
}

/// Eylemi bu kayıtta olmayan (bileşenin kendi bağladığı) kısayollar:
/// yalnızca kısayollar penceresinde gösterilir.
#[derive(Debug, Clone, Copy)]
pub struct Hint {
    pub accels: &'static str,
    pub section: &'static str,
    pub title: &'static str,
}

/// Sekme geçişleri `AdwTabView`in hazır kısayollarıdır; SFTP kısayolları
/// `file_pane`de bağlanır.
pub const HINTS: &[Hint] = &[
    Hint {
        accels: "<Ctrl>Page_Up <Ctrl>Page_Down",
        section: TABS,
        title: "Önceki / sonraki sekme",
    },
    Hint {
        accels: "<Ctrl>Tab <Ctrl><Shift>Tab",
        section: TABS,
        title: "Sekmeler arasında dolaş",
    },
    Hint {
        accels: "<Alt>1...<Alt>9",
        section: TABS,
        title: "1.–9. sekmeye geç",
    },
    Hint {
        accels: "<Ctrl><Shift>Page_Up <Ctrl><Shift>Page_Down",
        section: TABS,
        title: "Sekmeyi sola / sağa taşı",
    },
    Hint {
        accels: "<Ctrl>f",
        section: SFTP,
        title: "Klasörde süz",
    },
    Hint {
        accels: "<Ctrl>l",
        section: SFTP,
        title: "Yolu yaz",
    },
    Hint {
        accels: "<Ctrl>h",
        section: SFTP,
        title: "Gizli dosyaları göster",
    },
    Hint {
        accels: "<Alt>Up",
        section: SFTP,
        title: "Üst klasör",
    },
    Hint {
        accels: "F5",
        section: SFTP,
        title: "Yenile",
    },
    Hint {
        accels: "F2",
        section: SFTP,
        title: "Yeniden adlandır",
    },
    Hint {
        accels: "Delete",
        section: SFTP,
        title: "Sil",
    },
];

const TABS: &str = "Sekmeler";
const SFTP: &str = "SFTP";
const GENERAL: &str = "Genel";
const TERMINAL: &str = "Terminal";

pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut {
        action: win::SEARCH,
        accels: &["<Ctrl><Shift>k"],
        section: GENERAL,
        title: "Hostlarda ara",
    },
    Shortcut {
        action: win::LOCAL_TAB,
        accels: &["<Ctrl><Shift>t"],
        section: TERMINAL,
        title: "Yerel terminal sekmesi aç",
    },
    Shortcut {
        action: win::CLOSE_TAB,
        accels: &["<Ctrl><Shift>w"],
        section: TERMINAL,
        title: "Bölmeyi ya da sekmeyi kapat",
    },
    // Terminator'daki gibi: E dikey çizgiyle (yan yana), O yatay çizgiyle (alt alta).
    Shortcut {
        action: win::SPLIT_RIGHT,
        accels: &["<Ctrl><Shift>e"],
        section: TERMINAL,
        title: "Sağa böl",
    },
    Shortcut {
        action: win::SPLIT_DOWN,
        accels: &["<Ctrl><Shift>o"],
        section: TERMINAL,
        title: "Alta böl",
    },
    // Terminator/Tilix gibi Alt+ok: kabuklar bu tuşları çoğunlukla kullanmaz.
    Shortcut {
        action: "focus-pane::left",
        accels: &["<Alt>Left"],
        section: TERMINAL,
        title: "Soldaki bölmeye geç",
    },
    Shortcut {
        action: "focus-pane::right",
        accels: &["<Alt>Right"],
        section: TERMINAL,
        title: "Sağdaki bölmeye geç",
    },
    Shortcut {
        action: "focus-pane::up",
        accels: &["<Alt>Up"],
        section: TERMINAL,
        title: "Üstteki bölmeye geç",
    },
    Shortcut {
        action: "focus-pane::down",
        accels: &["<Alt>Down"],
        section: TERMINAL,
        title: "Alttaki bölmeye geç",
    },
    Shortcut {
        action: win::RECONNECT,
        accels: &["<Ctrl><Shift>r"],
        section: TERMINAL,
        title: "Yeniden bağlan",
    },
    Shortcut {
        action: win::COPY,
        accels: &["<Ctrl><Shift>c"],
        section: TERMINAL,
        title: "Kopyala",
    },
    Shortcut {
        action: win::PASTE,
        accels: &["<Ctrl><Shift>v"],
        section: TERMINAL,
        title: "Yapıştır",
    },
    Shortcut {
        action: win::NEW_HOST,
        accels: &["<Ctrl><Shift>n"],
        section: GENERAL,
        title: "Yeni host",
    },
    Shortcut {
        action: win::FIND,
        accels: &["<Ctrl><Shift>f"],
        section: TERMINAL,
        title: "Terminalde bul",
    },
    // GNOME Terminal'deki gibi Ctrl'li. Ctrl+- kabuğa ^_ (readline geri al)
    // gönderirdi; geri alma Ctrl+X Ctrl+U ile de yapılır.
    Shortcut {
        action: win::ZOOM_IN,
        accels: &["<Ctrl>plus", "<Ctrl>equal", "<Ctrl>KP_Add"],
        section: TERMINAL,
        title: "Yazıyı büyüt",
    },
    Shortcut {
        action: win::ZOOM_OUT,
        accels: &["<Ctrl>minus", "<Ctrl>KP_Subtract"],
        section: TERMINAL,
        title: "Yazıyı küçült",
    },
    Shortcut {
        action: win::ZOOM_RESET,
        accels: &["<Ctrl>0", "<Ctrl>KP_0"],
        section: TERMINAL,
        title: "Yazı boyutunu sıfırla",
    },
    Shortcut {
        action: win::SNIPPETS,
        accels: &["<Ctrl><Shift>s"],
        section: TERMINAL,
        title: "Komut parçacıkları",
    },
    Shortcut {
        action: win::BROADCAST,
        accels: &["<Ctrl><Shift>b"],
        section: TERMINAL,
        title: "Tüm bölmelere yaz",
    },
    Shortcut {
        action: win::BROADCAST_ALL,
        accels: &["<Ctrl><Alt><Shift>b"],
        section: TERMINAL,
        title: "Tüm sekmelere yaz",
    },
    // GNOME standardı. Ctrl+, terminal programları için anlamlı bir tuş üretmez.
    Shortcut {
        action: win::PREFERENCES,
        accels: &["<Ctrl>comma"],
        section: GENERAL,
        title: "Tercihler",
    },
];

/// `win.<ad>` biçimi.
pub fn detailed(action: &str) -> String {
    format!("win.{action}")
}
