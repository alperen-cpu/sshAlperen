//! Host dışa/içe aktarma dosyaları (ADR 0025). Biçim `domain::host_transfer`te;
//! burada yalnızca kullanıcının seçtiği yere yazma (`0600`, atomik) ve
//! okuma (sahiplik, izin ve boyut denetimiyle).

use std::path::Path;

use domain::host_transfer::HostExport;

use crate::{StoreError, secure_fs};

/// Dışa aktarma dosyasını yazar (varsa yerine geçer; onay dosya seçicide).
pub fn write(path: &Path, doc: &HostExport) -> Result<(), StoreError> {
    secure_fs::export_private(path, doc.to_json().as_bytes())
}

/// Dosyayı okur ve biçimini denetler; hata kullanıcıya gösterilecek metindir.
pub fn read(path: &Path) -> Result<HostExport, String> {
    let text = secure_fs::read_private(path)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "dosya bulunamadı".to_string())?;
    HostExport::from_json(&text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_then_read() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("hostlar.json");
        let doc = HostExport::from_library(&domain::HostLibrary::default());
        write(&path, &doc).unwrap();
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(read(&path).unwrap(), doc);
        std::fs::write(tmp.path().join("x.json"), "{\"a\":1}").unwrap();
        assert!(read(&tmp.path().join("x.json")).is_err());
    }
}
