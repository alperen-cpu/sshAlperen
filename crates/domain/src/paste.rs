//! Terminale yapıştırma güvenliği: birden çok satırlı metinde her satır
//! (eski kabuklarda, `mysql`, `sh` gibi istemcilerde) anında komut olarak
//! çalışabilir. Böyle bir yapıştırmadan önce kullanıcıya metnin özeti
//! gösterilir ve onay istenir (tercihten kapatılabilir).

/// Önizlemede gösterilen en çok satır ve satır uzunluğu.
const PREVIEW_LINES: usize = 6;
const PREVIEW_WIDTH: usize = 90;

/// Yapıştırma onay gerektiriyor mu: içinde satır sonu varsa (sondaki tek
/// satır sonu da Enter'a basar).
pub fn needs_confirm(text: &str) -> bool {
    text.contains(['\n', '\r'])
}

/// Onay penceresinin özeti: satır sayısı ve ilk satırlar (uzunlar kısaltılır,
/// kontrol karakterleri görünür işaretle değiştirilir).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastePreview {
    pub lines: usize,
    pub text: String,
}

pub fn preview(text: &str) -> PastePreview {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let all: Vec<&str> = normalized.trim_end_matches('\n').split('\n').collect();
    let mut shown: Vec<String> = all
        .iter()
        .take(PREVIEW_LINES)
        .map(|line| {
            let clean: String = line
                .chars()
                .map(|c| {
                    if c.is_control() && c != '\t' {
                        '�'
                    } else {
                        c
                    }
                })
                .collect();
            if clean.chars().count() > PREVIEW_WIDTH {
                let cut: String = clean.chars().take(PREVIEW_WIDTH - 1).collect();
                format!("{cut}…")
            } else {
                clean
            }
        })
        .collect();
    if all.len() > PREVIEW_LINES {
        shown.push(format!("… ve {} satır daha", all.len() - PREVIEW_LINES));
    }
    PastePreview {
        lines: all.len(),
        text: shown.join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_line_is_pasted_directly() {
        assert!(!needs_confirm("ls -la"));
        assert!(needs_confirm("ls -la\n"));
        assert!(needs_confirm("a\r\nb"));
    }

    #[test]
    fn preview_counts_and_truncates() {
        let p = preview("a\nb\n");
        assert_eq!(p.lines, 2);
        assert_eq!(p.text, "a\nb");
        let many = (1..=10)
            .map(|i| format!("satır {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let p = preview(&many);
        assert_eq!(p.lines, 10);
        assert!(p.text.ends_with("… ve 4 satır daha"));
        let long = "x".repeat(200);
        assert!(preview(&long).text.ends_with('…'));
        assert_eq!(preview("a\u{1b}[31m").text, "a�[31m");
    }
}
