//! SFTP panelindeki "bu klasörde süz" kutusu: dosya adını süzgeçle
//! karşılaştırır. Büyük/küçük harf ayrılmaz; Türkçe I/ı/İ/i aynı sayılır. Süzgeçte `*` ya da `?` varsa
//! kalıp olarak (`*.log`, `yedek-202?-*`) bütün ada uyar; yoksa adın içinde
//! geçmesi yeter.

/// Süzgeç en çok bu kadar karakter (fazlası kırpılır).
pub const MAX_CHARS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameFilter {
    pattern: Vec<char>,
    glob: bool,
}

impl NameFilter {
    /// Boş (ya da yalnızca boşluk) süzgeç `None`: her şey görünür.
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let pattern: Vec<char> = fold(text).take(MAX_CHARS).collect();
        let glob = pattern.iter().any(|c| matches!(c, '*' | '?'));
        Some(Self { pattern, glob })
    }

    pub fn matches(&self, name: &str) -> bool {
        let name: Vec<char> = fold(name).collect();
        if self.glob {
            glob_match(&self.pattern, &name)
        } else {
            name.windows(self.pattern.len()).any(|w| w == self.pattern)
        }
    }
}

/// Küçük harfe çevirir; `İ`nin bıraktığı birleşik noktayı atar, `ı`yı `i`
/// sayar (kullanıcı "INDIR" de yazsa "İndirilenler"i bulsun).
fn fold(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|&c| c != '\u{307}')
        .map(|c| if c == 'ı' { 'i' } else { c })
}

/// `*` herhangi bir dizi, `?` tek karakter. Geri izlemeli doğrusal eşleme
/// (en kötü durum O(n·m)); üstel patlama yok.
fn glob_match(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&c) if c == '?' || c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((sp, sn)) => {
                    p = sp + 1;
                    n = sn + 1;
                    star = Some((sp, sn + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(filter: &str, name: &str) -> bool {
        NameFilter::new(filter).expect("süzgeç").matches(name)
    }

    #[test]
    fn empty_filter_is_none() {
        assert!(NameFilter::new("").is_none());
        assert!(NameFilter::new("   ").is_none());
    }

    #[test]
    fn plain_text_is_case_insensitive_substring() {
        assert!(m("nginx", "Nginx.conf"));
        assert!(m("CONF", "nginx.conf"));
        assert!(m("İNDİR", "indirilenler"));
        assert!(m("INDIR", "İndirilenler"));
        assert!(m("ışık", "IŞIK.txt"));
        assert!(!m("apache", "nginx.conf"));
        assert!(m(" log ", "syslog.1"));
    }

    #[test]
    fn globs_match_whole_name() {
        assert!(m("*.log", "app.log"));
        assert!(m("*.LOG", "app.log"));
        assert!(!m("*.log", "app.log.1"));
        assert!(m("*.log*", "app.log.1"));
        assert!(m("yedek-202?-*", "yedek-2026-12.tar.gz"));
        assert!(!m("yedek-202?-*", "yedek-20261-12"));
        assert!(m("*", ""));
        assert!(m("a*b*c", "aXXbYYc"));
        assert!(!m("a*b*c", "aXXbYY"));
    }

    #[test]
    fn pathological_pattern_is_fast() {
        let name = "a".repeat(5000);
        let pattern = format!("{}b", "*a".repeat(100));
        assert!(!m(&pattern, &name));
    }
}
