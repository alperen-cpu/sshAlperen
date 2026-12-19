//! Terminalde bul (Ctrl+Shift+F): kullanıcının yazdığı metin düz metin
//! olarak aranır. VTE PCRE2 düzenli ifadesi beklediği için özel karakterler
//! burada kaçırılır; büyük harf yoksa büyük/küçük harf duyarsız aranır
//! (akıllı harf duyarlılığı).

/// PCRE2 derleme bayrakları (VTE `vte_regex_new_for_search` ile).
pub const PCRE2_CASELESS: u32 = 0x0000_0008;
/// VTE arama ifadelerinin çok satırlı derlenmesini şart koşar.
pub const PCRE2_MULTILINE: u32 = 0x0000_0400;

/// Aranacak ifade ve bayrakları; metin boşsa `None`.
pub fn literal_pattern(text: &str) -> Option<(String, u32)> {
    if text.is_empty() {
        return None;
    }
    let mut pattern = String::with_capacity(text.len() * 2);
    for c in text.chars() {
        if c.is_control() {
            continue;
        }
        if matches!(
            c,
            '\\' | '^' | '$' | '.' | '|' | '?' | '*' | '+' | '(' | ')' | '[' | ']' | '{' | '}'
        ) {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    if pattern.is_empty() {
        return None;
    }
    let mut flags = PCRE2_MULTILINE;
    if !text.chars().any(char::is_uppercase) {
        flags |= PCRE2_CASELESS;
    }
    Some((pattern, flags))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_smart_case() {
        let (p, f) = literal_pattern("a.b*(c)").unwrap();
        assert_eq!(p, r"a\.b\*\(c\)");
        assert_ne!(f & PCRE2_CASELESS, 0);
        let (p, f) = literal_pattern(r"C:\x [1]").unwrap();
        assert_eq!(p, r"C:\\x \[1\]");
        assert_eq!(f & PCRE2_CASELESS, 0);
        assert_ne!(f & PCRE2_MULTILINE, 0);
        assert_eq!(literal_pattern(""), None);
        assert_eq!(literal_pattern("\u{1b}"), None);
    }
}
