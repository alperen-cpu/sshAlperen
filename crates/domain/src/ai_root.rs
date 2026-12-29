//! Yapay zekânın root olarak çalıştırdığı komut (ADR 0029 eki): hosta normal
//! kullanıcıyla bağlanılır, `su` ile root'a geçilir, parolayı uygulama verir.
//! IO yoktur; akışı `app::model::ai_exec` taşır.

use crate::ai::RemoteCommand;

/// Root kabuğunun ilk işi olarak stderr'e yazdığı satır: `su`nun kendi
/// yazdıklarını komutun çıktısından ayırır ve geçişin başarıldığını gösterir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker(String);

impl Marker {
    /// `random`: her çalıştırmada yeni üretilir.
    pub fn new(random: [u8; 16]) -> Self {
        let hex: String = random.iter().map(|b| format!("{b:02x}")).collect();
        Self(format!("sshalperen-root-{hex}"))
    }
}

/// Uzak kabuğa verilen metin. `su -`: ortam ve `PATH` root'unkidir, bağlanan
/// kullanıcıdan bir şey geçmez. Komutun girdisi boştur; parola okunmadan
/// kalsa bile komut onu göremez.
pub fn su_command(command: &RemoteCommand, marker: &Marker) -> String {
    let script = format!(
        "printf '%s\\n' {} >&2\nexec </dev/null\n{}",
        marker.0,
        command.as_str()
    );
    format!("env LC_ALL=C /bin/su - root -c {}", quote(&script))
}

/// POSIX kabuğu için tek sözcük.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Gelen stderr parçasından sonra yapılacak iş.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Wait,
    /// `su` parolayı sordu. En çok bir kez döner: yanlış parola yinelenmez.
    SendPassword,
    /// Root'a geçildi; kalan baytlar komutun stderr'idir.
    Opened(Vec<u8>),
}

/// Root'a geçişi izler. Parola yalnızca `su` sorunca gönderilir: bağlanan
/// kullanıcı zaten root ise `su` sormaz ve parola okunmadan ortada kalırdı.
#[derive(Debug)]
pub struct RootGate {
    marker: Marker,
    seen: Vec<u8>,
    asked: bool,
}

impl RootGate {
    const KEEP: usize = 16 * 1024;

    pub fn new(marker: Marker) -> Self {
        Self {
            marker,
            seen: Vec::new(),
            asked: false,
        }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Step {
        self.seen.extend_from_slice(bytes);
        let line = format!("{}\n", self.marker.0);
        if let Some(at) = self
            .seen
            .windows(line.len())
            .position(|w| w == line.as_bytes())
        {
            let rest = self.seen.split_off(at + line.len());
            return Step::Opened(rest);
        }
        if self.seen.len() > 2 * Self::KEEP {
            self.seen.drain(..self.seen.len() - Self::KEEP);
        }
        if !self.asked && self.seen.trim_ascii_end().ends_with(b"assword:") {
            self.asked = true;
            return Step::SendPassword;
        }
        Step::Wait
    }

    /// Geçilemediyse araca ve kayda yazılacak neden (sunucunun son sözü).
    pub fn failure(&self) -> String {
        let text = crate::ai::clean(&self.seen);
        let text = text.trim().trim_start_matches("Password:").trim();
        let skip = text.chars().count().saturating_sub(300);
        let tail: String = text.chars().skip(skip).collect();
        let said = tail.split_whitespace().collect::<Vec<_>>().join(" ");
        if said.is_empty() {
            "sunucu bir neden bildirmedi".into()
        } else {
            said
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_is_quoted_as_one_word() {
        let command = RemoteCommand::new("echo 'a b' \"$HOME\"; id").unwrap();
        let marker = Marker::new([0xab; 16]);
        let text = su_command(&command, &marker);
        assert!(text.starts_with("env LC_ALL=C /bin/su - root -c 'printf '\\''%s\\n'\\'' sshalp"));
        assert!(text.ends_with("exec </dev/null\necho '\\''a b'\\'' \"$HOME\"; id'"));
    }

    #[test]
    fn password_is_sent_once_and_only_when_asked() {
        let marker = Marker::new([1; 16]);
        let line = format!("{}\n", marker.0);
        let mut gate = RootGate::new(marker.clone());
        assert_eq!(gate.push(b"Hos geldin\nPass"), Step::Wait);
        assert_eq!(gate.push(b"word: "), Step::SendPassword);
        assert_eq!(gate.push(b"\nPassword: "), Step::Wait);
        let (a, b) = line.split_at(9);
        assert_eq!(gate.push(a.as_bytes()), Step::Wait);
        assert_eq!(
            gate.push(format!("{b}hata").as_bytes()),
            Step::Opened(b"hata".to_vec())
        );

        // Zaten root: soru yok, parola gönderilmez.
        let mut gate = RootGate::new(marker.clone());
        assert_eq!(gate.push(line.as_bytes()), Step::Opened(Vec::new()));

        let mut gate = RootGate::new(marker);
        gate.push(b"Password: ");
        gate.push(b"su: Authentication failure\n\x1b[31m");
        assert_eq!(gate.failure(), "su: Authentication failure");
        for _ in 0..100 {
            gate.push(&[b'x'; 1000]);
        }
        assert!(gate.seen.len() <= 2 * RootGate::KEEP && gate.failure().len() <= 300);
    }
}
