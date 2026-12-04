# Claude için proje notları

Kod yazmadan önce `docs/ARCHITECTURE.md` ve `SECURITY.md` oku; oradaki kurallar
bağlayıcıdır. Özetle:

- Katmanlar: `domain` (saf, IO yok) ← `ssh-config`, `store` ← `app` (GTK). Ters bağımlılık yok.
- argv yalnızca `domain::SessionSpec::command` içinde üretilir; kabuk kullanılmaz.
- Dışarıdan gelen metin `domain::validate` tiplerinden geçmeden kullanılmaz.
- Uygulama dosyalarına yalnızca `store::secure_fs` ile erişilir.
- Parola/anahtar saklanmaz, `~/.ssh/config`e yazılmaz, host anahtarı kontrolü gevşetilmez.
- Arayüz bileşeni = GObject alt sınıfı (`app/src/ui/<ad>.rs`) + şablon (`resources/ui/<ad>.ui`).
- Eylem/kısayol eklerken `app/src/actions.rs`.
- Kod yorumları ve kullanıcıya görünen metinler Türkçe.
- Mimari karar → `docs/adr/` altına ADR; yapılan/ertelenen işler → `ROADMAP.md`.

Bitirmeden önce: `cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.
