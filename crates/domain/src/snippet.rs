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
    pub(crate) id: u32,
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
pub fn terminal_input(command: &str, run: bool) -> String {
    let mut text = command.replace("\r\n", "\n").replace('\n', "\r");
    if run {
        text.push('\r');
    }
    text
}

// --- Değişkenler: `{{hedef}}` (ADR 0015 eki) ---

/// Değişken adı en çok bu kadar karakter.
pub const VARIABLE_NAME_MAX: usize = 32;
/// Değişken değeri en çok bu kadar karakter.
pub const VARIABLE_VALUE_MAX: usize = 512;
/// Bir parçacıkta sorulacak en çok değişken (fazlası metin kalır).
pub const MAX_VARIABLES: usize = 8;

/// Komutun parçası: düz metin ya da değişken adı.
enum Segment<'a> {
    Text(&'a str),
    Var(&'a str),
}

/// Değişken adı harfle başlar; harf, rakam, `_` ve `-` içerir. Böylece
/// `{{.Names}}` gibi Go şablonları (docker, kubectl) değişken sayılmaz.
fn is_variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(char::is_alphabetic)
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        && name.chars().count() <= VARIABLE_NAME_MAX
}

fn segments(command: &str) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    let mut rest = command;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            break;
        };
        let name = after[..end].trim();
        if is_variable_name(name) {
            if start > 0 {
                out.push(Segment::Text(&rest[..start]));
            }
            out.push(Segment::Var(name));
            rest = &after[end + 2..];
        } else {
            // Değişken değil: `{{` metin olarak kalır, aramaya sonrasından devam.
            out.push(Segment::Text(&rest[..start + 2]));
            rest = after;
        }
    }
    if !rest.is_empty() {
        out.push(Segment::Text(rest));
    }
    out
}

/// Komuttaki değişken adları, ilk geçiş sırasıyla ve tekrarsız
/// (en çok [`MAX_VARIABLES`]).
pub fn variables(command: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for segment in segments(command) {
        if let Segment::Var(name) = segment
            && !names.iter().any(|n| n == name)
            && names.len() < MAX_VARIABLES
        {
            names.push(name.to_string());
        }
    }
    names
}

/// Değişkenin değeri: terminale yazılacağı için denetim karakteri (satır
/// sonu dahil; komutu erken çalıştırırdı) içeremez. Boş olabilir.
pub fn check_variable_value(value: &str) -> Result<(), ValidationError> {
    if value.chars().count() > VARIABLE_VALUE_MAX {
        return Err(ValidationError::TooLong {
            max: VARIABLE_VALUE_MAX,
        });
    }
    if let Some(c) = value.chars().find(|c| c.is_control()) {
        return Err(ValidationError::InvalidChar(c));
    }
    Ok(())
}

/// `{{ad}}` yerlerine değerleri koyar. Değeri verilmeyen değişken olduğu
/// gibi kalır. Değerler kabuk için tırnaklanmaz: kullanıcı terminale
/// kendisi yazıyormuş gibi davranılır.
pub fn fill(command: &str, values: &[(String, String)]) -> Result<String, ValidationError> {
    for (_, value) in values {
        check_variable_value(value)?;
    }
    let mut out = String::with_capacity(command.len());
    for segment in segments(command) {
        match segment {
            Segment::Text(text) => out.push_str(text),
            Segment::Var(name) => match values.iter().find(|(n, _)| n == name) {
                Some((_, value)) => out.push_str(value),
                None => {
                    out.push_str("{{");
                    out.push_str(name);
                    out.push_str("}}");
                }
            },
        }
    }
    Ok(out)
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
    pub(crate) snippets: Vec<Snippet>,
    /// Yeni parçacık numaraları (ADR 0027); dosyaya yazılmaz.
    #[serde(skip)]
    ids: crate::ids::IdSource,
}

impl Default for SnippetLibrary {
    fn default() -> Self {
        Self {
            schema_version: Self::CURRENT_VERSION,
            snippets: Vec::new(),
            ids: crate::ids::IdSource::default(),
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

    /// Yeni parçacık numaralarının tohumu (uygulama yüklerken verir; ADR 0027).
    pub fn set_id_seed(&mut self, seed: u64) {
        self.ids = crate::ids::IdSource::new(seed);
    }

    fn new_id(&mut self) -> u32 {
        let used: Vec<u64> = self.snippets.iter().map(|s| u64::from(s.id)).collect();
        let id = self.ids.next(crate::ids::SNIPPET_IDS, &used);
        u32::try_from(id).expect("parçacık numarası aralığı u32'ye sığar")
    }

    /// Eşitleme öncesinden kalan sıralı numaraları çakışmayacak numaralara
    /// taşır (ADR 0027). Tohum verilmemişse hiçbir şey yapmaz.
    pub fn reassign_legacy_ids(&mut self) -> Vec<(u32, u32)> {
        if !self.ids.is_seeded() {
            return Vec::new();
        }
        let mut moved = Vec::new();
        for i in 0..self.snippets.len() {
            let old = self.snippets[i].id;
            if !crate::ids::SNIPPET_IDS.is_legacy(u64::from(old)) {
                continue;
            }
            let new = self.new_id();
            self.snippets[i].id = new;
            moved.push((old, new));
        }
        moved
    }

    /// Yeni parçacık; sınıra ulaşıldıysa `None`.
    pub fn add(&mut self, draft: SnippetDraft) -> Option<u32> {
        if self.snippets.len() >= MAX_SNIPPETS {
            return None;
        }
        let id = self.new_id();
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

    fn values(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn variables_are_unique_and_ordered() {
        assert_eq!(
            variables("nc -zv {{hedef}} {{ port }} && ping {{hedef}}"),
            ["hedef", "port"]
        );
        assert!(variables("df -h").is_empty());
        assert_eq!(variables("echo {{servis_adı}}"), ["servis_adı"]);
    }

    #[test]
    fn go_templates_and_broken_braces_are_not_variables() {
        assert!(variables("docker ps --format '{{.Names}}\t{{.Status}}'").is_empty());
        assert!(variables("echo {{ }} {{1abc}} {{a b}} {{yarım").is_empty());
        assert_eq!(variables("x {{.Names}} {{hedef}}"), ["hedef"]);
        let long = format!("{{{{{}}}}}", "a".repeat(VARIABLE_NAME_MAX + 1));
        assert!(variables(&long).is_empty());
    }

    #[test]
    fn variable_count_is_capped() {
        let cmd: String = (0..20).map(|i| format!("{{{{v{i}}}}} ")).collect();
        assert_eq!(variables(&cmd).len(), MAX_VARIABLES);
    }

    #[test]
    fn fill_replaces_every_occurrence_and_keeps_templates() {
        let cmd = "docker logs {{ad}} --format '{{.Names}}' # {{ad}} {{diğer}}";
        assert_eq!(
            fill(cmd, &values(&[("ad", "web")])).unwrap(),
            "docker logs web --format '{{.Names}}' # web {{diğer}}"
        );
        assert_eq!(
            fill("ping {{ hedef }}", &values(&[("hedef", "")])).unwrap(),
            "ping "
        );
    }

    #[test]
    fn fill_rejects_control_characters_in_values() {
        assert!(matches!(
            fill("ping {{h}}", &values(&[("h", "x\nrm -rf ~")])),
            Err(ValidationError::InvalidChar('\n'))
        ));
        assert!(matches!(
            fill("ping {{h}}", &values(&[("h", "\u{1b}[31m")])),
            Err(ValidationError::InvalidChar('\u{1b}'))
        ));
        let long = "a".repeat(VARIABLE_VALUE_MAX + 1);
        assert!(fill("{{h}}", &values(&[("h", &long)])).is_err());
    }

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

    #[test]
    fn seeded_snippet_ids_and_legacy_reassignment() {
        let mut lib = SnippetLibrary::default();
        let old = lib
            .add(SnippetDraft::new("Disk", "df -h", true).unwrap())
            .unwrap();
        assert_eq!(old, 1);
        lib.set_id_seed(9);
        let fresh = lib
            .add(SnippetDraft::new("Bellek", "free -h", true).unwrap())
            .unwrap();
        assert!(!crate::ids::SNIPPET_IDS.is_legacy(u64::from(fresh)));
        let moved = lib.reassign_legacy_ids();
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].0, old);
        assert!(lib.get(old).is_none());
        assert_eq!(lib.get(moved[0].1).unwrap().name(), "Disk");
    }
}
