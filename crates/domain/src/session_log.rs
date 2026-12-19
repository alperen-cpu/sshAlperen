//! Otomatik oturum kayıtları (ADR 0024): her ssh oturumunun ekran dökümü,
//! zaman damgalı. Burada yalnızca biçim kuralları var (dosya adı, başlık,
//! satır); dosyaya yazma `store::session_logs`, satırları okuma `app`te.

/// Bir kayıt dosyasının en büyük boyutu: aşılırsa kayıt not düşülerek durur
/// (ör. `cat` ile dev dosya basılırsa disk dolmasın).
pub const MAX_LOG_BYTES: u64 = 64 * 1024 * 1024;

/// Kayıt dosyalarının uzantısı; temizlik yalnızca bunlara dokunur.
pub const EXTENSION: &str = "log";

/// Dosya adı: `<damga>_<oturum>.log`. `stamp` uygulamanın ürettiği
/// `YYYY-AA-GG_SSDDss` biçimidir; oturum adından yalnızca güvenli
/// karakterler alınır (yol ayıracı, boşluk, kontrol karakteri yok).
pub fn file_name(stamp: &str, title: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    let stamp: String = stamp.chars().filter(|c| safe(*c)).take(32).collect();
    let mut slug: String = title
        .chars()
        .map(|c| if safe(c) { c } else { '-' })
        .take(60)
        .collect();
    slug = slug.trim_matches(|c| c == '-' || c == '.').to_string();
    if slug.is_empty() {
        slug = "oturum".into();
    }
    format!("{stamp}_{slug}.{EXTENSION}")
}

/// Uygulamanın yazdığı kayıt dosyası mı (temizlikte başka dosyaya dokunulmaz)?
pub fn is_log_file_name(name: &str) -> bool {
    name.len() <= 120
        && !name.starts_with('.')
        && name.ends_with(&format!(".{EXTENSION}"))
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Dosyanın başı: kim, nereye, ne zaman.
pub fn header(title: &str, address: &str, started: &str) -> String {
    let clean = |s: &str| -> String { s.chars().filter(|c| !c.is_control()).collect() };
    format!(
        "# sshAlperen oturum kaydı\n# Oturum: {}\n# Hedef: {}\n# Başlangıç: {}\n",
        clean(title),
        clean(address),
        clean(started)
    )
}

/// Ekrandan okunan bir satır: `[SS:DD:ss] metin` (sondaki boşluklar atılır).
pub fn line(time: &str, text: &str) -> String {
    format!("[{time}] {}\n", text.trim_end())
}

/// Olay satırı (bağlantı bitti, yeniden bağlanıldı…).
pub fn event(time: &str, text: &str) -> String {
    format!("# {time} {text}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_safe() {
        assert_eq!(
            file_name("2026-12-19_101500", "Ev sunucusu (NAS)"),
            "2026-12-19_101500_Ev-sunucusu--NAS.log"
        );
        assert_eq!(file_name("x/../y", "../../etc"), "x..y_etc.log");
        assert_eq!(file_name("s", "ğüş"), "s_oturum.log");
        assert!(is_log_file_name(&file_name("2026-12-19_101500", "web-1")));
        assert!(!is_log_file_name("hosts.toml"));
        assert!(!is_log_file_name(".gizli.log"));
        assert!(!is_log_file_name("a b.log"));
    }

    #[test]
    fn header_and_lines() {
        let h = header("web-1", "deploy@web-1\u{1b}[31m", "2026-12-19 10:15:00");
        assert!(h.contains("# Hedef: deploy@web-1[31m\n"));
        assert_eq!(line("10:15:01", "ls -la   "), "[10:15:01] ls -la\n");
        assert_eq!(
            event("10:20:00", "Bağlantı bitti"),
            "# 10:20:00 Bağlantı bitti\n"
        );
    }
}
