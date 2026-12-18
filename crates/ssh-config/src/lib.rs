//! `~/.ssh/config` okuyucu.
//!
//! Uygulama, host listesini kendi veritabanında değil doğrudan OpenSSH'ın
//! config dosyasında tutar; bu crate o dosyadan gösterilecek hostları çıkarır.
//! OpenSSH'ın kurallarını izler: anahtar kelimeler büyük/küçük harf duyarsızdır,
//! her ayar için *ilk* bulunan değer geçerlidir ve `Host *` gibi joker bloklar
//! somut hostlara varsayılan değer sağlar.
//!
//! Dosya yalnızca okunur, asla yazılmaz.

#![forbid(unsafe_code)]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use domain::{HostAlias, HostEntry};

/// Okuma sonucu: hostlar ve kullanıcıya gösterilecek uyarılar.
#[derive(Debug, Default)]
pub struct LoadResult {
    pub hosts: Vec<HostEntry>,
    /// Atlanan alias'lar, okunamayan include dosyaları vb.
    pub warnings: Vec<String>,
}

/// Verilen config dosyasını okur. Göreli `Include` yolları `base_dir`e göre
/// çözülür (kullanıcı config'i için `~/.ssh`). Dosya yoksa boş sonuç döner.
pub fn load(path: &Path, base_dir: &Path) -> io::Result<LoadResult> {
    if !path.exists() {
        return Ok(LoadResult::default());
    }
    let mut parser = Parser::default();
    parser.read_file(path, base_dir, 0)?;
    Ok(parser.finish())
}

/// Bellekteki config metnini ayrıştırır (`Include` satırları yok sayılır).
pub fn parse(text: &str) -> LoadResult {
    let mut parser = Parser::default();
    parser.read_text(text, None, 0);
    parser.finish()
}

/// İç içe `Include` için üst sınır (OpenSSH da 16 kullanır).
const MAX_INCLUDE_DEPTH: usize = 16;

/// Bir `Host` (ya da `Match`) bloğu ve içindeki ayarlar, dosyadaki sırasıyla.
struct Block {
    /// `Match` blokları koşulludur; liste için hiçbir host'a uygulanmaz.
    patterns: Option<Vec<String>>,
    settings: Vec<(String, String)>,
}

#[derive(Default)]
struct Parser {
    blocks: Vec<Block>,
    /// Somut host adları, ilk görülme sırasıyla; yanında ana dosyadaki satır
    /// numarası (Include ile gelenlerde yok).
    aliases: Vec<(HostAlias, Option<usize>)>,
    warnings: Vec<String>,
}

impl Parser {
    fn read_file(&mut self, path: &Path, base_dir: &Path, depth: usize) -> io::Result<()> {
        let text = fs::read_to_string(path)?;
        self.read_text(&text, Some(base_dir), depth);
        Ok(())
    }

    fn read_text(&mut self, text: &str, base_dir: Option<&Path>, depth: usize) {
        for (index, line) in text.lines().enumerate() {
            let Some((key, args)) = split_line(line) else {
                continue;
            };
            match key.as_str() {
                "host" => {
                    for a in args.iter().filter(|a| !is_pattern(a)) {
                        match HostAlias::new(a.as_str()) {
                            Ok(alias) if !self.aliases.iter().any(|(x, _)| x == &alias) => {
                                let line = (depth == 0).then_some(index + 1);
                                self.aliases.push((alias, line));
                            }
                            Ok(_) => {}
                            Err(e) => self.warnings.push(format!("Host {a:?} atlandı: {e}")),
                        }
                    }
                    self.blocks.push(Block {
                        patterns: Some(args),
                        settings: Vec::new(),
                    });
                }
                "match" => self.blocks.push(Block {
                    patterns: None,
                    settings: Vec::new(),
                }),
                "include" => match base_dir {
                    Some(_) if depth >= MAX_INCLUDE_DEPTH => {
                        self.warnings.push("Include derinlik sınırı aşıldı".into());
                    }
                    Some(base) => {
                        for arg in &args {
                            self.include(arg, base, depth);
                        }
                    }
                    None => {}
                },
                _ => {
                    let value = args.join(" ");
                    match self.blocks.last_mut() {
                        Some(block) => block.settings.push((key, value)),
                        // İlk `Host` satırından önceki ayarlar tüm hostlara uygulanır.
                        None => self.blocks.push(Block {
                            patterns: Some(vec!["*".into()]),
                            settings: vec![(key, value)],
                        }),
                    }
                }
            }
        }
    }

    fn include(&mut self, arg: &str, base: &Path, depth: usize) {
        let expanded = expand_tilde(arg);
        let full = if Path::new(&expanded).is_absolute() {
            PathBuf::from(expanded)
        } else {
            base.join(expanded)
        };
        let paths = match glob::glob(&full.to_string_lossy()) {
            Ok(paths) => paths,
            Err(e) => {
                self.warnings.push(format!("Include {arg:?} geçersiz: {e}"));
                return;
            }
        };
        for path in paths.flatten() {
            // Okunamayan include dosyası tüm listeyi bozmasın; OpenSSH de atlar.
            if let Err(e) = self.read_file(&path, base, depth + 1) {
                self.warnings
                    .push(format!("Include {} okunamadı: {e}", path.display()));
            }
        }
    }

    fn finish(self) -> LoadResult {
        let hosts = self
            .aliases
            .into_iter()
            .map(|(alias, line)| {
                let mut host = HostEntry::new(alias);
                host.line = line;
                let mut seen_proxy_command = false;
                let name = host.alias.as_str().to_string();
                for block in &self.blocks {
                    let Some(patterns) = &block.patterns else {
                        continue;
                    };
                    if !patterns_match(patterns, &name) {
                        continue;
                    }
                    for (key, value) in &block.settings {
                        match key.as_str() {
                            "hostname" if host.hostname.is_none() => {
                                host.hostname = Some(value.replace("%h", &name));
                            }
                            "user" if host.user.is_none() => host.user = Some(value.clone()),
                            "port" if host.port.is_none() => host.port = value.parse().ok(),
                            "identityfile" if host.identity_file.is_none() => {
                                host.identity_file = Some(value.clone());
                            }
                            "proxyjump" if host.proxy_jump.is_none() => {
                                host.proxy_jump = Some(value.clone());
                            }
                            // İlk değer geçerlidir (OpenSSH kuralı); `none` proxy yok demektir.
                            "proxycommand" if !seen_proxy_command => {
                                seen_proxy_command = true;
                                host.proxy_command = !value.eq_ignore_ascii_case("none");
                            }
                            _ => {}
                        }
                    }
                }
                host
            })
            .collect();
        LoadResult {
            hosts,
            warnings: self.warnings,
        }
    }
}

/// Bir satırı (küçük harfli anahtar, argümanlar) olarak böler.
/// `Anahtar Değer`, `Anahtar=Değer` ve çift tırnaklı argümanları destekler.
fn split_line(line: &str) -> Option<(String, Vec<String>)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let key_end = line
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(line.len());
    let key = line[..key_end].to_ascii_lowercase();
    let rest = line[key_end..].trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);

    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    for c in rest.chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    args.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            c => {
                current.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(current);
    }
    Some((key, args))
}

fn is_pattern(s: &str) -> bool {
    s.contains(['*', '?']) || s.starts_with('!')
}

/// OpenSSH `Host` eşleşmesi: `!desen` eşleşirse host hariç tutulur,
/// aksi halde en az bir olumlu desen eşleşmelidir.
fn patterns_match(patterns: &[String], alias: &str) -> bool {
    let mut matched = false;
    for p in patterns {
        if let Some(neg) = p.strip_prefix('!') {
            if wildcard_match(neg, alias) {
                return false;
            }
        } else if wildcard_match(p, alias) {
            matched = true;
        }
    }
    matched
}

/// `*` ve `?` destekleyen, büyük/küçük harf duyarsız joker eşleşmesi.
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

fn expand_tilde(path: &str) -> String {
    match (path.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => format!("{home}/{rest}"),
        _ => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aliases(r: &LoadResult) -> Vec<&str> {
        r.hosts.iter().map(|h| h.alias.as_str()).collect()
    }

    #[test]
    fn basic_hosts_and_case_insensitive_keys() {
        let r = parse(
            "Host web\n  HostName 10.0.0.5\n  user deploy\n  PORT 2222\n\nHost db\n  Hostname db.local\n",
        );
        assert_eq!(aliases(&r), ["web", "db"]);
        assert_eq!(r.hosts[0].line, Some(1));
        assert_eq!(r.hosts[1].line, Some(6));
        assert_eq!(r.hosts[0].subtitle(), "deploy@10.0.0.5:2222");
        assert_eq!(r.hosts[1].subtitle(), "db.local");
    }

    #[test]
    fn first_value_wins_and_wildcards_provide_defaults() {
        let r = parse("Host web\n  User alice\nHost *\n  User root\n  Port 2200\nHost other\n");
        assert_eq!(r.hosts[0].user.as_deref(), Some("alice"));
        assert_eq!(r.hosts[0].port, Some(2200));
        assert_eq!(r.hosts[1].user.as_deref(), Some("root"));
    }

    #[test]
    fn proxy_command_is_only_flagged() {
        let r = parse(
            "Host a\n  ProxyCommand ssh -W %h:%p gw\nHost b\n  ProxyCommand none\nHost *\n  ProxyCommand nc %h %p\nHost c\n",
        );
        assert!(r.hosts[0].proxy_command);
        // İlk değer geçerli: `none` sonradan gelen joker ayarı ezer.
        assert!(!r.hosts[1].proxy_command);
        assert!(r.hosts[2].proxy_command);
    }

    #[test]
    fn patterns_are_not_listed_and_negation_excludes() {
        let r = parse("Host *.prod !bastion.prod\n  User ops\nHost app.prod bastion.prod\n");
        assert_eq!(aliases(&r), ["app.prod", "bastion.prod"]);
        assert_eq!(r.hosts[0].user.as_deref(), Some("ops"));
        assert_eq!(r.hosts[1].user, None);
    }

    #[test]
    fn equals_syntax_quotes_and_comments() {
        let r = parse("# yorum\nHost=\"box\"\n  HostName=example.com\n  Port = 22\n");
        assert_eq!(aliases(&r), ["box"]);
        assert_eq!(r.hosts[0].subtitle(), "example.com");
    }

    #[test]
    fn unsafe_aliases_are_skipped_with_warning() {
        let r = parse("Host -oProxyCommand=evil \"two words\" good\n");
        assert_eq!(aliases(&r), ["good"]);
        assert_eq!(r.warnings.len(), 2);
    }

    #[test]
    fn match_blocks_are_ignored() {
        let r = parse("Host a\nMatch user x\n  User nope\n");
        assert_eq!(r.hosts[0].user, None);
    }

    #[test]
    fn hostname_token() {
        let r = parse("Host *.lan\n  HostName %h.example\nHost nas.lan\n");
        assert_eq!(r.hosts[0].hostname.as_deref(), Some("nas.lan.example"));
    }

    #[test]
    fn include_is_followed_and_missing_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("conf.d")).unwrap();
        fs::write(dir.path().join("config"), "Include conf.d/*\nHost main\n").unwrap();
        fs::write(dir.path().join("conf.d/extra"), "Host extra\n  User bob\n").unwrap();
        let r = load(&dir.path().join("config"), dir.path()).unwrap();
        assert_eq!(aliases(&r), ["extra", "main"]);
        assert_eq!(r.hosts[0].user.as_deref(), Some("bob"));
        // Satır numarası yalnızca ana dosyadaki hostlar için.
        assert_eq!(r.hosts[0].line, None);
        assert_eq!(r.hosts[1].line, Some(2));

        let r = load(&dir.path().join("nope"), dir.path()).unwrap();
        assert!(r.hosts.is_empty());
    }

    #[test]
    fn recursive_include_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("config"), "Host a\nInclude config\n").unwrap();
        let r = load(&dir.path().join("config"), dir.path()).unwrap();
        assert_eq!(aliases(&r), ["a"]);
        assert!(r.warnings.iter().any(|w| w.contains("derinlik")));
    }

    #[test]
    fn wildcard_matching() {
        assert!(wildcard_match("*", "anything"));
        assert!(wildcard_match("web-?", "web-1"));
        assert!(!wildcard_match("web-?", "web-10"));
        assert!(wildcard_match("*.example.*", "a.example.com"));
    }
}
