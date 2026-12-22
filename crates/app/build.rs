use std::path::{Path, PathBuf};

fn main() {
    glib_build_tools::compile_resources(
        &["resources"],
        "resources/resources.gresource.xml",
        "sshalperen.gresource",
    );
    google_client();
}

/// Google Drive eşitlemesinin OAuth istemcisi (ADR 0028). Depoya girmez:
/// ortam değişkenlerinden (`SSHALPEREN_GOOGLE_CLIENT_ID`,
/// `SSHALPEREN_GOOGLE_CLIENT_SECRET`) ya da depo kökündeki Google Cloud
/// Console'dan indirilen `client_secret_*.json` dosyasından okunur. Yoksa
/// uygulama Google girişini sunmaz (klasörle eşitleme kalır).
fn google_client() {
    const ID: &str = "SSHALPEREN_GOOGLE_CLIENT_ID";
    const SECRET: &str = "SSHALPEREN_GOOGLE_CLIENT_SECRET";
    println!("cargo:rerun-if-env-changed={ID}");
    println!("cargo:rerun-if-env-changed={SECRET}");
    if let (Ok(id), Ok(secret)) = (std::env::var(ID), std::env::var(SECRET)) {
        emit(&id, &secret);
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Dosya sonradan eklenirse `build.rs`e dokunmak yeter (kök klasörü
    // izlemek `target/` yüzünden her derlemede yeniden çalıştırırdı).
    let Some(file) = client_file(&root) else {
        return;
    };
    println!("cargo:rerun-if-changed={}", file.display());
    let Ok(text) = std::fs::read_to_string(&file) else {
        return;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        println!("cargo:warning=Google istemci dosyası okunamadı");
        return;
    };
    let client = &json["installed"];
    if let (Some(id), Some(secret)) = (
        client["client_id"].as_str(),
        client["client_secret"].as_str(),
    ) {
        emit(id, secret);
    }
}

fn client_file(root: &Path) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("client_secret_") && n.ends_with(".json"))
        })
        .collect();
    files.sort();
    files.pop()
}

fn emit(id: &str, secret: &str) {
    let ok = |s: &str| !s.is_empty() && s.len() < 512 && s.bytes().all(|b| b.is_ascii_graphic());
    if ok(id) && ok(secret) {
        println!("cargo:rustc-env=SSHALPEREN_GOOGLE_CLIENT_ID={id}");
        println!("cargo:rustc-env=SSHALPEREN_GOOGLE_CLIENT_SECRET={secret}");
    }
}
