//! Komut parçacıkları (ADR 0015): sık yazılan komutlar, terminale tek
//! tıkla yazılır. Kalıcılık `store`un işidir (`snippets.toml`).
//!
//! Parçacık **şifrelenmez**: parola ya da anahtar yazılmamalıdır (arayüz
//! uyarır). Terminale yalnızca kullanıcının yazabileceği metin gider:
//! kaçış dizisi ve diğer denetim karakterleri (ESC, NUL…) parçacıkta
//! bulunamaz; satır sonu ve sekme izinlidir.

use serde::{Deserialize, Serialize};

use crate::validate::ValidationError;

/// Ad: kırpılır, boş olamaz, denetim karakteri içeremez.
pub const NAME_MAX: usize = 64;
/// Komut: en çok bu kadar karakter.
pub const COMMAND_MAX: usize = 4096;
/// Dosyada tutulan en çok parçacık.
pub const MAX_SNIPPETS: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    id: u32,
    name: String,
    command: String,
    /// Yazdıktan sonra Enter'a basılsın mı (komut hemen çalışır).
    #[serde(default)]
    run: bool,
}

impl Snippet {
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn command(&self) -> &str {
        &self.command
    }

    pub fn runs(&self) -> bool {
        self.run
    }

    /// Terminale gönderilecek baytlar: satır sonları Enter'a (`\r`) çevrilir;
    /// `run` ise sona Enter eklenir.
    pub fn input(&self) -> Vec<u8> {
        terminal_input(&self.command, self.run).into_bytes()
    }
}

/// [`Snippet::input`] ve hazır parçacıklar için ortak dönüşüm.
pub(crate) fn terminal_input(command: &str, run: bool) -> String {
    let mut text = command.replace("\r\n", "\n").replace('\n', "\r");
    if run {
        text.push('\r');
    }
    text
}

/// Doğrulanmış parçacık bilgisi (ekleme ve düzenleme formu).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetDraft {
    name: String,
    command: String,
    run: bool,
}

impl SnippetDraft {
    pub fn new(name: &str, command: &str, run: bool) -> Result<Self, SnippetError> {
        Ok(Self {
            name: check_name(name).map_err(SnippetError::Name)?,
            command: check_command(command).map_err(SnippetError::Command)?,
            run,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnippetError {
    #[error("ad {0}")]
    Name(ValidationError),
    #[error("komut {0}")]
    Command(ValidationError),
}

fn check_name(s: &str) -> Result<String, ValidationError> {
    let s = s.trim();
    if s.is_empty() {
        return Err(ValidationError::Empty);
    }
    if s.chars().count() > NAME_MAX {
        return Err(ValidationError::TooLong { max: NAME_MAX });
    }
    if let Some(c) = s.chars().find(|c| c.is_control()) {
        return Err(ValidationError::InvalidChar(c));
    }
    Ok(s.to_string())
}

/// Sondaki boşluk ve satır sonları atılır (Enter'ı `run` belirler).
fn check_command(s: &str) -> Result<String, ValidationError> {
    let s = s.trim_end();
    if s.trim().is_empty() {
        return Err(ValidationError::Empty);
    }
    if s.chars().count() > COMMAND_MAX {
        return Err(ValidationError::TooLong { max: COMMAND_MAX });
    }
    if let Some(c) = s
        .chars()
        .find(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(ValidationError::InvalidChar(c));
    }
    Ok(s.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnippetLibrary {
    pub schema_version: u32,
    snippets: Vec<Snippet>,
}

impl Default for SnippetLibrary {
    fn default() -> Self {
        Self {
            schema_version: Self::CURRENT_VERSION,
            snippets: Vec::new(),
        }
    }
}

impl SnippetLibrary {
    pub const CURRENT_VERSION: u32 = 1;

    /// Ada göre sıralı (büyük/küçük harf duyarsız).
    pub fn snippets(&self) -> Vec<Snippet> {
        let mut list = self.snippets.clone();
        list.sort_by_cached_key(|s| (s.name.to_lowercase(), s.id));
        list
    }

    pub fn get(&self, id: u32) -> Option<&Snippet> {
        self.snippets.iter().find(|s| s.id == id)
    }

    /// Yeni parçacık; sınıra ulaşıldıysa `None`.
    pub fn add(&mut self, draft: SnippetDraft) -> Option<u32> {
        if self.snippets.len() >= MAX_SNIPPETS {
            return None;
        }
        let id = self.snippets.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        self.snippets.push(Snippet {
            id,
            name: draft.name,
            command: draft.command,
            run: draft.run,
        });
        Some(id)
    }

    /// Bu komut kütüphanede var mı (hazır parçacıklar iki kez eklenmesin).
    pub fn has_command(&self, command: &str) -> bool {
        let command = command.trim_end();
        self.snippets.iter().any(|s| s.command == command)
    }

    /// Birden çok parçacık ekler; aynı komutu taşıyanları ve sınırı aşanları
    /// atlar. Eklenen sayısını döner.
    pub fn add_all(&mut self, drafts: impl IntoIterator<Item = SnippetDraft>) -> usize {
        let mut added = 0;
        for draft in drafts {
            if self.has_command(&draft.command) {
                continue;
            }
            if self.add(draft).is_none() {
                break;
            }
            added += 1;
        }
        added
    }

    pub fn update(&mut self, id: u32, draft: SnippetDraft) {
        if let Some(s) = self.snippets.iter_mut().find(|s| s.id == id) {
            s.name = draft.name;
            s.command = draft.command;
            s.run = draft.run;
        }
    }

    pub fn remove(&mut self, id: u32) {
        self.snippets.retain(|s| s.id != id);
    }

    /// Dosyadan okunan belge: geçersiz ya da tekrarlanan kayıtlar atılır.
    pub fn sanitized(mut self) -> Self {
        let mut seen = Vec::new();
        self.snippets.retain(|s| {
            let valid = s.id != 0
                && !seen.contains(&s.id)
                && check_name(&s.name).as_deref() == Ok(s.name.as_str())
                && check_command(&s.command).as_deref() == Ok(s.command.as_str());
            seen.push(s.id);
            valid
        });
        self.snippets.truncate(MAX_SNIPPETS);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_all_skips_existing_commands() {
        let mut lib = SnippetLibrary::default();
        lib.add(SnippetDraft::new("Disk", "df -h", true).unwrap());
        let added = lib.add_all([
            SnippetDraft::new("Disk 2", "df -h  ", true).unwrap(),
            SnippetDraft::new("Bellek", "free -h", true).unwrap(),
        ]);
        assert_eq!(added, 1);
        assert_eq!(lib.snippets().len(), 2);
        assert!(lib.has_command("free -h"));
    }

    #[test]
    fn draft_rejects_escape_sequences_and_empty_values() {
        assert!(SnippetDraft::new("disk", "df -h", true).is_ok());
        assert!(matches!(
            SnippetDraft::new("  ", "ls", false),
            Err(SnippetError::Name(ValidationError::Empty))
        ));
        assert!(matches!(
            SnippetDraft::new("renk", "printf '\u{1b}[31m'", false),
            Err(SnippetError::Command(ValidationError::InvalidChar(
                '\u{1b}'
            )))
        ));
        assert!(matches!(
            SnippetDraft::new("boş", " \n ", false),
            Err(SnippetError::Command(ValidationError::Empty))
        ));
        assert!(SnippetDraft::new("ad\u{7}", "ls", false).is_err());
    }

    #[test]
    fn input_turns_newlines_into_enter() {
        let mut lib = SnippetLibrary::default();
        let id = lib
            .add(SnippetDraft::new("iki", "cd /tmp\nls -la\n\n", true).expect("geçerli"))
            .expect("eklendi");
        assert_eq!(lib.get(id).expect("var").input(), b"cd /tmp\rls -la\r");
        let id = lib
            .add(SnippetDraft::new("yaz", "systemctl status ", false).expect("geçerli"))
            .expect("eklendi");
        assert_eq!(lib.get(id).expect("var").input(), b"systemctl status");
    }

    #[test]
    fn library_add_update_remove_and_sort() {
        let mut lib = SnippetLibrary::default();
        let b = lib
            .add(SnippetDraft::new("b", "echo b", false).expect("geçerli"))
            .expect("eklendi");
        let a = lib
            .add(SnippetDraft::new("A", "echo a", false).expect("geçerli"))
            .expect("eklendi");
        assert_ne!(a, b);
        let names: Vec<_> = lib
            .snippets()
            .iter()
            .map(|s| s.name().to_string())
            .collect();
        assert_eq!(names, ["A", "b"]);
        lib.update(b, SnippetDraft::new("c", "echo c", true).expect("geçerli"));
        assert!(lib.get(b).expect("var").runs());
        lib.remove(a);
        assert!(lib.get(a).is_none());
        assert_eq!(lib.snippets().len(), 1);
    }

    #[test]
    fn sanitize_drops_invalid_and_duplicate_entries() {
        let text = r#"
            schema_version = 1
            [[snippets]]
            id = 1
            name = "iyi"
            command = "uptime"
            [[snippets]]
            id = 1
            name = "tekrar"
            command = "ls"
            [[snippets]]
            id = 2
            name = "kötü"
            command = "echo \u001b[2J"
        "#;
        let lib: SnippetLibrary = toml::from_str(text).expect("okunur");
        let lib = lib.sanitized();
        assert_eq!(lib.snippets().len(), 1);
        assert_eq!(lib.get(1).expect("var").name(), "iyi");
    }
}
