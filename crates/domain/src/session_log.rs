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

/// Kayıt dosyasının başlığından okunan bilgi (Oturum kayıtları ekranı).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeaderInfo {
    pub title: String,
    pub address: String,
    pub started: String,
}

/// [`header`]ın yazdığı satırları okur; eksik alan boş kalır. Yalnızca ilk
/// birkaç satıra bakılır, kontrol karakterleri atılır.
pub fn parse_header(text: &str) -> HeaderInfo {
    let clean = |s: &str| -> String {
        s.trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect()
    };
    let mut info = HeaderInfo::default();
    for line in text.lines().take(6) {
        if let Some(v) = line.strip_prefix("# Oturum: ") {
            info.title = clean(v);
        } else if let Some(v) = line.strip_prefix("# Hedef: ") {
            info.address = clean(v);
        } else if let Some(v) = line.strip_prefix("# Başlangıç: ") {
            info.started = clean(v);
        }
    }
    info
}

/// Başlığı okunamayan dosya için addan: `2026-12-19_101500_web-1.log` →
/// (`2026-12-19 10:15:00`, `web-1`).
pub fn parse_file_name(name: &str) -> Option<(String, String)> {
    let stem = name.strip_suffix(&format!(".{EXTENSION}"))?;
    let (date, rest) = stem.split_once('_')?;
    let (time, title) = rest.split_once('_')?;
    if date.len() != 10 || time.len() != 6 || !time.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let when = format!("{date} {}:{}:{}", &time[0..2], &time[2..4], &time[4..6]);
    Some((when, title.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_file_name_round_trip() {
        let text =
            header("web-1", "deploy@10.0.0.5", "2026-12-19 10:15:00") + &line("10:15:02", "ls");
        let info = parse_header(&text);
        assert_eq!(info.title, "web-1");
        assert_eq!(info.address, "deploy@10.0.0.5");
        assert_eq!(info.started, "2026-12-19 10:15:00");
        assert_eq!(parse_header("rastgele\n").title, "");
        assert_eq!(
            parse_file_name("2026-12-19_101500_web-1.log"),
            Some(("2026-12-19 10:15:00".into(), "web-1".into()))
        );
        assert_eq!(parse_file_name("notlar.log"), None);
    }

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
