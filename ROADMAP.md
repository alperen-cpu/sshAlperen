# Yol haritası

Her faz, bir öncekinin altyapısı oturduktan sonra başlar. Bir fazda yapılmayan
iş "ileride" diye koda yarım bırakılmaz; buraya yazılır.

## Faz 1: Çekirdek ve altyapı ✅

- [x] Katmanlı workspace: `domain` / `ssh-config` / `store` / `app`
- [x] Doğrulanmış tipler ve tek noktadan komut satırı üretimi
- [x] Oturum durum makinesi; koparsa Enter ya da Ctrl+Shift+R ile yeniden bağlanma
- [x] Güvenli dosya katmanı (0700/0600, atomik yazma, sahiplik denetimi)
- [x] Sürümlü ayar dosyası (`settings.toml`)
- [x] GTK şablonları, CSS, eylem kaydı, liste modeli
- [x] Lint kuralları, cargo-audit, cargo-deny
- [x] Yerel geliştirme altyapısı: `make`, bacon, VS Code ayarları, ayrı geliştirme sürümü
- [x] Mimari, güvenlik, ADR belgeleri

## Faz 2: Günlük kullanım

- [x] Ayarlar penceresi (yazı tipi, tema, kaydırma geçmişi; anında uygulanır)
- [x] Yerleşim iskeleti: sabit "Hostlar" sekmesi, bölüm menüsü, host kartları
- [ ] Kısayol yardım penceresi
- [x] Favoriler ve gruplar (hosts.toml, alias'a bağlı; kart menüsü ve sağ tık)
- [x] Arayüz duman testi (`make smoke`, `make check` içinde)
- [x] Grup yeniden adlandırma ve silme; boş grup oluşturma
- [x] Etiketler (host başına birden çok; kenar çubuğunda süzgeç, yeniden adlandırma/kaldırma)
- [x] Arayüzden host ekleme/düzenleme/silme (hosts.toml; ADR 0005). Config hostlarında yalnızca grup/etiket/favori
- [x] LockAlperen tasarım dili: palet, kenar çubuğu, kutucuklar; açık/koyu sistem temasını izler
- [x] Termius düzeni: gruplar "Tüm hostlar"da kutucuk, gruba girip çıkma; "Yeni host ▾" menüsünde yeni grup
- [x] Sürükle-bırak: host kartı → grup (taşı), Tüm hostlar/geri düğmesi (gruptan çıkar), Favoriler, etiket
- [x] Sekmeler Termius gibi sabit genişlikte, soldan
- [ ] Kayıtlı hostlar için kimlik dosyası ve jump host alanları (doğrulanmış tiplerle)
- [ ] Kayıtlı hostu "terminalde de kullan" için config satırı olarak kopyalama
- [ ] `~/.ssh/config` değişince listeyi kendiliğinden yenileme
- [ ] Sekme kapatırken açık bağlantı için onay
- [ ] Bölünmüş paneller
- [ ] Masaüstü dosyası ve simge; `.deb` paketi

## Faz 3: Dosya ve ağ araçları

- [ ] ControlMaster ile bağlantı paylaşımı (ADR gerekli)
- [ ] Çift panelli SFTP tarayıcısı
- [ ] Kayıtlı port yönlendirme kuralları (L/R/D)
- [ ] Snippet'ler

## Görsel kimlik (Faz 3 sonrası)

Özellikler oturduktan sonra yapılır; öncesinde cila boşa gider.

- [ ] Renk paleti ve tipografi (Termius'tan esinlenen ama kendine ait)
- [ ] Host kartlarında işletim sistemi/etiket simgeleri, renk etiketleri
- [ ] Uygulama simgesi

## Faz 4: Gelişmiş

- [ ] Birden çok sunucuya aynı komutu gönderme
- [ ] Oturum kaydı (isteğe bağlı, yerel)
