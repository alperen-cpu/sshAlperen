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
    pub const RECONNECT: &str = "reconnect";
    pub const COPY: &str = "copy";
    pub const PASTE: &str = "paste";
    pub const RELOAD_HOSTS: &str = "reload-hosts";
    pub const PREFERENCES: &str = "preferences";
    pub const NEW_HOST: &str = "new-host";
    /// Anahtarlık ekranını açar.
    pub const KEYCHAIN: &str = "keychain";
    /// Hedef: host kimliği (`HostKey::token`, ör. `c:web`, `s:3`).
    pub const EDIT_HOST: &str = "edit-host";
    /// SFTP sekmesinde sağ panelde hostu açar. Hedef: host kimliği.
    pub const OPEN_SFTP: &str = "open-sftp";
    /// GitHub'a son sürümü sorar (ADR 0012).
    pub const CHECK_UPDATES: &str = "check-updates";
    /// Başlıktaki parçacık menüsünü açar (ADR 0015).
    pub const SNIPPETS: &str = "snippets";
    pub const MANAGE_SNIPPETS: &str = "manage-snippets";
    /// Seçili sekmede yazılanları tüm bölmelere gönderir (durumlu, `b`).
    pub const BROADCAST: &str = "broadcast";
    /// Önceki açılışta açık olan oturumları yeniden açar (ADR 0016).
    pub const RESTORE_SESSIONS: &str = "restore-sessions";
}

#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    pub action: &'static str,
    pub accels: &'static [&'static str],
}

pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut {
        action: win::SEARCH,
        accels: &["<Ctrl><Shift>k"],
    },
    Shortcut {
        action: win::LOCAL_TAB,
        accels: &["<Ctrl><Shift>t"],
    },
    Shortcut {
        action: win::CLOSE_TAB,
        accels: &["<Ctrl><Shift>w"],
    },
    // Terminator'daki gibi: E dikey çizgiyle (yan yana), O yatay çizgiyle (alt alta).
    Shortcut {
        action: win::SPLIT_RIGHT,
        accels: &["<Ctrl><Shift>e"],
    },
    Shortcut {
        action: win::SPLIT_DOWN,
        accels: &["<Ctrl><Shift>o"],
    },
    Shortcut {
        action: win::RECONNECT,
        accels: &["<Ctrl><Shift>r"],
    },
    Shortcut {
        action: win::COPY,
        accels: &["<Ctrl><Shift>c"],
    },
    Shortcut {
        action: win::PASTE,
        accels: &["<Ctrl><Shift>v"],
    },
    Shortcut {
        action: win::NEW_HOST,
        accels: &["<Ctrl><Shift>n"],
    },
    Shortcut {
        action: win::SNIPPETS,
        accels: &["<Ctrl><Shift>s"],
    },
    Shortcut {
        action: win::BROADCAST,
        accels: &["<Ctrl><Shift>b"],
    },
    // GNOME standardı. Ctrl+, terminal programları için anlamlı bir tuş üretmez.
    Shortcut {
        action: win::PREFERENCES,
        accels: &["<Ctrl>comma"],
    },
];

/// `win.<ad>` biçimi.
pub fn detailed(action: &str) -> String {
    format!("win.{action}")
}
