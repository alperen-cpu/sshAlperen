//! Terminal çıktısındaki web adresleri: Ctrl+tıkla tarayıcıda açılır.
//! Yalnızca `http`/`https`; uzak sunucunun ürettiği metin olduğu için
//! açmadan önce [`safe_url`] ile yeniden denetlenir (başka şema, kontrol
//! karakteri, aşırı uzunluk reddedilir).

/// VTE eşleme ifadesi (PCRE2). Sondaki noktalama (cümle sonu, parantez)
/// adrese katılmaz.
pub const URL_PATTERN: &str = r#"\bhttps?://[^\s<>"'`]*[^\s<>"'`.,;:!?)\]}]"#;

/// En uzun kabul edilen adres.
pub const URL_MAX: usize = 2048;

/// Açılabilir adres mi; öyleyse olduğu gibi döner.
pub fn safe_url(text: &str) -> Option<&str> {
    let lower = text.get(..8).unwrap_or(text).to_ascii_lowercase();
    let scheme_ok = lower.starts_with("http://") || lower.starts_with("https://");
    let host_part = text.split_once("://").map_or("", |(_, rest)| rest);
    (scheme_ok
        && text.len() <= URL_MAX
        && !host_part.is_empty()
        && !text.chars().any(|c| c.is_control() || c.is_whitespace()))
    .then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_web_urls_open() {
        assert_eq!(
            safe_url("https://example.com/a?b=1"),
            Some("https://example.com/a?b=1")
        );
        assert!(safe_url("HTTP://Example.com").is_some());
        assert_eq!(safe_url("file:///etc/passwd"), None);
        assert_eq!(safe_url("javascript:alert(1)"), None);
        assert_eq!(safe_url("https://"), None);
        assert_eq!(safe_url("https://a.com/\u{1b}[0m"), None);
        assert_eq!(
            safe_url(&format!("https://a.com/{}", "x".repeat(URL_MAX))),
            None
        );
    }
}
