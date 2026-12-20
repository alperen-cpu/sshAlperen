//! Dosya izinleri (SFTP › İzinler…): `0o755` ↔ "755" ↔ "rwxr-xr-x".
//! Yalnızca okuma/yazma/çalıştırma bitleri (`0o777`) değiştirilir;
//! setuid/setgid/yapışkan bit bu arayüzden ayarlanmaz.

use crate::validate::ValidationError;

/// Değiştirilebilen bitler.
pub const MASK: u32 = 0o777;

/// Kim: sahip, grup, diğerleri (sıra: ekranda soldan sağa / yukarıdan aşağı).
pub const WHO: [&str; 3] = ["Sahip", "Grup", "Diğer"];
/// Ne: okuma, yazma, çalıştırma.
pub const WHAT: [&str; 3] = ["Okuma", "Yazma", "Çalıştırma"];

/// `who` (0 sahip, 1 grup, 2 diğer) ve `what` (0 okuma, 1 yazma,
/// 2 çalıştırma) için bit.
pub fn bit(who: usize, what: usize) -> u32 {
    debug_assert!(who < 3 && what < 3);
    1 << ((2 - who) * 3 + (2 - what))
}

/// "755" biçimi.
pub fn octal(mode: u32) -> String {
    format!("{:03o}", mode & MASK)
}

/// "rwxr-xr-x" biçimi.
pub fn symbolic(mode: u32) -> String {
    let mut out = String::with_capacity(9);
    for who in 0..3 {
        for (what, c) in ['r', 'w', 'x'].into_iter().enumerate() {
            out.push(if mode & bit(who, what) != 0 { c } else { '-' });
        }
    }
    out
}

/// Kullanıcının yazdığı sekizlik değer: tam üç rakam (0–7).
pub fn parse_octal(text: &str) -> Result<u32, ValidationError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ValidationError::Empty);
    }
    if let Some(c) = text.chars().find(|c| !('0'..='7').contains(c)) {
        return Err(ValidationError::InvalidChar(c));
    }
    if text.len() != 3 {
        return Err(ValidationError::TooLong { max: 3 });
    }
    u32::from_str_radix(text, 8).map_err(|_| ValidationError::Empty)
}

/// Eski izinlerin yalnızca `0o777` kısmını `new` ile değiştirir; diğer
/// bitler (setuid vb.) korunur.
pub fn apply(old: u32, new: u32) -> u32 {
    (old & !MASK) | (new & MASK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_round_trip() {
        assert_eq!(octal(0o100755), "755");
        assert_eq!(symbolic(0o755), "rwxr-xr-x");
        assert_eq!(symbolic(0o640), "rw-r-----");
        assert_eq!(symbolic(0), "---------");
        assert_eq!(parse_octal(" 644 ").unwrap(), 0o644);
    }

    #[test]
    fn bits_cover_mask_exactly_once() {
        let mut all = 0;
        for who in 0..3 {
            for what in 0..3 {
                assert_eq!(all & bit(who, what), 0);
                all |= bit(who, what);
            }
        }
        assert_eq!(all, MASK);
        assert_eq!(bit(0, 0), 0o400);
        assert_eq!(bit(2, 2), 0o001);
    }

    #[test]
    fn rejects_bad_octal() {
        assert!(parse_octal("").is_err());
        assert!(parse_octal("788").is_err());
        assert!(parse_octal("75").is_err());
        assert!(parse_octal("4755").is_err());
        assert!(parse_octal("-75").is_err());
    }

    #[test]
    fn apply_keeps_special_bits() {
        assert_eq!(apply(0o104755, 0o700), 0o104700);
        assert_eq!(apply(0o644, 0o7777), 0o777);
    }
}
