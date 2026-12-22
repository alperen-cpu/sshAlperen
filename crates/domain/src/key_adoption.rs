//! Diskteki anahtar dosyalarını kasaya almak (ADR 0026): host yalnızca
//! anahtarın **yolunu** biliyorsa (`IdentityFile ~/.ssh/id_ed25519`) anahtar
//! o bilgisayara bağlı kalır. Kasaya alınınca anahtar şifreli kasada durur,
//! host kasadaki anahtarı kullanır.
//!
//! Burada yalnızca karar verilir (saf): hangi hostlar hangi dosyayı
//! kullanıyor ve taşıma kütüphaneye/kasaya nasıl yazılır. Dosyayı okumak ve
//! anahtarı doğrulamak uygulamanın işidir. Diskteki dosyaya dokunulmaz;
//! `~/.ssh/config` değişmez (ADR 0004): config hostları kasadaki anahtarı
//! kimlik bilgisi olarak kullanır (ssh'ye `-i` ile verilir, config'tekinin
//! önüne geçer).

use crate::host::HostEntry;
use crate::library::{HostKey, HostLibrary, SavedId};
use crate::vault::{KeyId, VaultData};

/// Bir anahtar dosyası ve onu kullanan hostlar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFileUse {
    /// Yazıldığı gibi (`~` açılmamış olabilir).
    pub path: String,
    /// Ekrandaki sırayla.
    pub hosts: Vec<HostKey>,
    /// Hostlardan birinde kayıtlı dosya parolası var mı (ilk bulunan).
    pub has_passphrase: bool,
}

/// Kasaya alınabilecek anahtar dosyaları: yolu olan ve kasadan anahtar
/// seçilmemiş hostlar, dosyaya göre gruplanır (ilk geçiş sırasıyla).
pub fn disk_key_uses(
    library: &HostLibrary,
    config: &[HostEntry],
    vault: &VaultData,
) -> Vec<KeyFileUse> {
    let mut uses: Vec<KeyFileUse> = Vec::new();
    for item in library.items(config) {
        let path = match &item.key {
            HostKey::Saved(_) => item.identity.as_ref().map(|i| i.as_str().to_string()),
            HostKey::Config(alias) => config
                .iter()
                .find(|e| e.alias == *alias)
                .and_then(|e| e.identity_file.clone()),
        };
        let Some(path) = path.filter(|p| !p.trim().is_empty()) else {
            continue;
        };
        let credential = vault.credential(&item.key);
        if credential.is_some_and(|c| c.key.is_some()) {
            continue;
        }
        let pass = credential
            .and_then(|c| c.key_passphrase.as_ref())
            .is_some_and(|p| !p.is_empty());
        match uses.iter_mut().find(|u| u.path == path) {
            Some(u) => {
                u.hosts.push(item.key.clone());
                u.has_passphrase |= pass;
            }
            None => uses.push(KeyFileUse {
                path,
                hosts: vec![item.key.clone()],
                has_passphrase: pass,
            }),
        }
    }
    uses
}

/// Dosya için denenecek parola: onu kullanan hostlarda kayıtlı ilk parola.
pub fn passphrase_for(use_: &KeyFileUse, vault: &VaultData) -> Option<crate::vault::Secret> {
    use_.hosts.iter().find_map(|h| {
        vault
            .credential(h)
            .and_then(|c| c.key_passphrase.clone())
            .filter(|p| !p.is_empty())
    })
}

/// Taşımanın kasa kısmı: her host kasadaki anahtarı kullanır (parolası
/// korunur; dosya parolası anahtara taşınmış olmalı). Kasada olmayan
/// anahtara atama yapılmaz. Dönen: yolu kaldırılacak kayıtlı hostlar
/// (kütüphane ayrıca güncellenir: [`HostLibrary::clear_saved_identity`]).
pub fn adopt(vault: &mut VaultData, assignments: &[(HostKey, KeyId)]) -> Vec<SavedId> {
    let mut saved = Vec::new();
    for (host, id) in assignments {
        if vault.key(id).is_none() {
            continue;
        }
        let password = vault.credential(host).and_then(|c| c.password.clone());
        vault.set_credential(host, password, Some(id.clone()), None);
        if let HostKey::Saved(s) = host
            && !saved.contains(s)
        {
            saved.push(*s);
        }
    }
    saved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Connection, HostLabel, HostMeta};
    use crate::validate::{HostAlias, Hostname, IdentityFile};
    use crate::vault::{Secret, VaultKey};

    fn conn(label: &str, identity: Option<&str>) -> Connection {
        Connection {
            label: HostLabel::new(label).unwrap(),
            hostname: Hostname::new("10.0.0.1").unwrap(),
            user: None,
            port: None,
            identity: identity.map(|i| IdentityFile::new(i).unwrap()),
            jump: None,
        }
    }

    fn key(id: &str) -> VaultKey {
        VaultKey::new(
            KeyId::new(id).unwrap(),
            HostLabel::new("id_ed25519").unwrap(),
            "ssh-ed25519".into(),
            "SHA256:x".into(),
            "ssh-ed25519 AAAA".into(),
            Secret::new("-----BEGIN OPENSSH PRIVATE KEY-----"),
            None,
        )
    }

    #[test]
    fn groups_hosts_by_file_and_skips_vault_keys() {
        let mut lib = HostLibrary::default();
        let a = lib.add_saved(conn("a", Some("~/.ssh/id_ed25519")), HostMeta::default());
        let b = lib.add_saved(conn("b", Some("~/.ssh/id_ed25519")), HostMeta::default());
        let c = lib.add_saved(conn("c", Some("~/.ssh/eski")), HostMeta::default());
        let _none = lib.add_saved(conn("d", None), HostMeta::default());
        let mut entry = HostEntry::new(HostAlias::new("web").unwrap());
        entry.identity_file = Some("~/.ssh/eski".into());
        let mut vault = VaultData::default();
        vault.add_key(key("0a"));
        vault.set_credential(
            &HostKey::Saved(c),
            None,
            None,
            Some(Secret::new("dosya parolası")),
        );
        let uses = disk_key_uses(&lib, &[entry.clone()], &vault);
        assert_eq!(uses.len(), 2);
        let shared = uses.iter().find(|u| u.path == "~/.ssh/id_ed25519").unwrap();
        assert_eq!(shared.hosts.len(), 2);
        assert!(shared.hosts.contains(&HostKey::Saved(a)));
        assert!(shared.hosts.contains(&HostKey::Saved(b)));
        let old = uses.iter().find(|u| u.path == "~/.ssh/eski").unwrap();
        assert!(old.hosts.contains(&HostKey::Config(entry.alias.clone())));
        assert!(old.has_passphrase);
        assert_eq!(
            passphrase_for(old, &vault).unwrap().expose(),
            "dosya parolası"
        );

        // Kasadan anahtar seçilmiş host listelenmez.
        vault.set_credential(
            &HostKey::Saved(a),
            None,
            Some(KeyId::new("0a").unwrap()),
            None,
        );
        let uses = disk_key_uses(&lib, &[entry], &vault);
        let shared = uses.iter().find(|u| u.path == "~/.ssh/id_ed25519").unwrap();
        assert_eq!(shared.hosts, vec![HostKey::Saved(b)]);
    }

    #[test]
    fn adopt_switches_to_vault_key_and_keeps_password() {
        let mut lib = HostLibrary::default();
        let a = lib.add_saved(conn("a", Some("~/.ssh/id_ed25519")), HostMeta::default());
        let alias = HostAlias::new("web").unwrap();
        let mut vault = VaultData::default();
        vault.add_key(key("0a"));
        vault.set_credential(
            &HostKey::Saved(a),
            Some(Secret::new("sudo parolası")),
            None,
            Some(Secret::new("dosya parolası")),
        );
        let id = KeyId::new("0a").unwrap();
        let missing = KeyId::new("0b").unwrap();
        let saved = adopt(
            &mut vault,
            &[
                (HostKey::Saved(a), id.clone()),
                (HostKey::Config(alias.clone()), id.clone()),
                (HostKey::Saved(a), missing),
            ],
        );
        assert_eq!(saved, vec![a]);
        for s in saved {
            lib.clear_saved_identity(s);
        }
        let c = vault.credential(&HostKey::Saved(a)).unwrap();
        assert_eq!(c.key.as_ref(), Some(&id));
        assert_eq!(c.password.as_ref().unwrap().expose(), "sudo parolası");
        assert!(c.key_passphrase.is_none());
        assert!(
            lib.saved(a)
                .unwrap()
                .connection()
                .unwrap()
                .identity
                .is_none()
        );
        assert_eq!(
            vault
                .credential(&HostKey::Config(alias))
                .unwrap()
                .key
                .as_ref(),
            Some(&id)
        );
    }
}
