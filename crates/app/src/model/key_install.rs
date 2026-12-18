//! "Sunucuya yükle…" (ADR 0020): genel anahtarı sunucunun
//! `~/.ssh/authorized_keys` dosyasına SFTP ile ekler. Uzak kabuk ve komut
//! yoktur: `~/.ssh` yoksa `0700` oluşturulur, dosya okunur (en çok 1 MiB),
//! anahtar zaten varsa dokunulmaz, yoksa yalnızca **sonuna eklenir**
//! (var olan içerik hiçbir zaman kısaltılmaz; yeni dosya `0600`).

use domain::authorized_keys::{KeyLine, MAX_FILE};
use domain::sftp::{self, Attrs, CHUNK, OpenMode};

use super::sftp::{SftpClient, expect_data, expect_status};

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installed {
    Added,
    /// Anahtar dosyada zaten vardı.
    AlreadyThere,
}

pub async fn install(client: &SftpClient, key: &KeyLine) -> Result<Installed> {
    let err = |e: super::sftp::SftpError| e.to_string();
    let home = client.realpath(b".").await.map_err(err)?;
    let ssh_dir = sftp::join(&home, b".ssh");
    match client.stat(&ssh_dir).await {
        Ok(attrs) if attrs.is_dir() => {}
        Ok(_) => return Err("~/.ssh bir dizin değil".into()),
        Err(e) if e.is_not_found() => {
            client.mkdir(&ssh_dir).await.map_err(err)?;
            // sshd StrictModes: başkalarının yazamaması gerekir.
            client.set_mode(&ssh_dir, 0o700).await.map_err(err)?;
        }
        Err(e) => return Err(err(e)),
    }
    let path = sftp::join(&ssh_dir, b"authorized_keys");
    let existing = match client.stat(&path).await {
        Ok(attrs) => {
            let size = attrs.size.unwrap_or(0);
            if size > MAX_FILE {
                return Err("authorized_keys çok büyük".into());
            }
            read_all(client, &path, size).await?
        }
        Err(e) if e.is_not_found() => Vec::new(),
        Err(e) => return Err(err(e)),
    };
    if key.is_in(&existing) {
        return Ok(Installed::AlreadyThere);
    }
    let data = key.append_to(&existing);
    let handle = client
        .open(&path, OpenMode::Append, Attrs::with_mode(0o600))
        .await
        .map_err(err)?;
    // APPEND'i yok sayan sunucularda da sona yazılsın diye konum dosya boyu.
    let offset = existing.len() as u64;
    let written = client
        .write(&handle, offset, data)
        .get()
        .await
        .map_err(err)
        .and_then(|r| expect_status(r).map_err(err));
    let closed = client.close_handle(&handle).await.map_err(err);
    written.and(closed)?;
    Ok(Installed::Added)
}

async fn read_all(client: &SftpClient, path: &[u8], size: u64) -> Result<Vec<u8>> {
    let err = |e: super::sftp::SftpError| e.to_string();
    let handle = client
        .open(path, OpenMode::Read, Attrs::default())
        .await
        .map_err(err)?;
    let mut out = Vec::new();
    let result = async {
        loop {
            let reply = client
                .read(&handle, out.len() as u64, CHUNK)
                .get()
                .await
                .map_err(err)?;
            match expect_data(reply).map_err(err)? {
                Some(chunk) if !chunk.is_empty() => {
                    out.extend_from_slice(&chunk);
                    if out.len() as u64 > MAX_FILE.max(size) {
                        return Err("authorized_keys çok büyük".to_string());
                    }
                }
                _ => return Ok(()),
            }
        }
    }
    .await;
    let _ = client.close_handle(&handle).await;
    result.map(|()| out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        let ctx = gtk::glib::MainContext::new();
        ctx.with_thread_default(|| ctx.block_on(f))
            .expect("ana bağlam alınamadı")
    }

    /// sftp-server geçici dizinde başlatılır: `realpath(".")` ev dizini
    /// yerine orayı döndürür.
    #[test]
    fn appends_once_and_keeps_existing_lines() {
        let server = "/usr/lib/openssh/sftp-server";
        if !std::path::Path::new(server).exists() {
            return;
        }
        let home = tempfile::tempdir().expect("geçici dizin");
        let key = KeyLine::parse("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGx0 test").unwrap();
        block_on(async {
            let cmd = domain::session::test_command(&[
                "/usr/bin/env",
                "-C",
                home.path().to_str().unwrap(),
                server,
            ]);
            let client = SftpClient::connect(&cmd, &[], Vec::new()).await.unwrap();

            assert_eq!(install(&client, &key).await, Ok(Installed::Added));
            let ssh = home.path().join(".ssh");
            let mode =
                |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&ssh), 0o700);
            assert_eq!(mode(&ssh.join("authorized_keys")), 0o600);
            assert_eq!(install(&client, &key).await, Ok(Installed::AlreadyThere));

            // Var olan, satır sonuyla bitmeyen dosya korunur.
            std::fs::write(ssh.join("authorized_keys"), b"ssh-rsa ESKI").unwrap();
            assert_eq!(install(&client, &key).await, Ok(Installed::Added));
            assert_eq!(
                std::fs::read_to_string(ssh.join("authorized_keys")).unwrap(),
                "ssh-rsa ESKI\nssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGx0 test\n"
            );
        });
    }
}
