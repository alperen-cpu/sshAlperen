# ADR 0025: Hostları dışa/içe aktarma

- Durum: Kabul edildi
- Tarih: 2026-12-20
- İlgili: ADR 0005 (kayıtlı hostlar), ADR 0007 (kasa), ADR 0018 (kasa yedeği).

## Bağlam
Hostları başka bir bilgisayara taşımak ya da ekip arkadaşıyla paylaşmak için
tek yol hepsini elle yeniden girmekti. Kasa yedeği (ADR 0018) parolaları
taşır ama host listesini paylaşmaya uygun değildir (ana parola gerekir).

## Karar
- ☰ ve "Yeni host ▾" menüsünde "Hostları dışa aktar…" / "Hostları içe
  aktar…". Biçim `domain::host_transfer` (JSON, `"format":
  "sshalperen-hosts"`, `version` 1); dosya işi `store::host_transfer`.
- Yalnızca uygulamada kayıtlı hostlar yazılır: ad, adres, kullanıcı, port,
  anahtar dosyasının **yolu**, ara sunucu, grup, etiketler, favori,
  yönlendirmeler. `~/.ssh/config` hostları yazılmaz (onlar zaten o
  dosyadadır; istenirse önce "Uygulamaya aktar").
- **Parola, anahtar, anahtar parolası ve kasa işareti yazılmaz.** Son
  bağlanma zamanı ve işletim sistemi de yazılmaz.
- Dosya kullanıcının seçtiği yere `0600` ve atomik yazılır
  (`secure_fs::export_private`).
- İçe aktarırken dosya `read_private` ile okunur (bize ait, başkalarınca
  yazılamaz, 1 MB sınırı); türü ve sürümü denetlenir, en çok 10 000 host.
  Özet gösterilip onay istenir. Her host form doğrulamasından geçer
  (`HostDraft::validate`: `-` ile başlayan adres vb. reddedilir); geçersiz
  olan atlanır, aynı ad+adres+kullanıcı+port ikinci kez eklenmez. Grup,
  etiket ve yönlendirme geçersizse yalnızca o alan atlanır.

## Sonuçlar
- Paylaşılan dosya gizli bilgi içermez; yine de iç ağ adresleri içerir,
  dosya `0600` yazılır.
- İçe aktarılan hostlarda kimlik doğrulama yeniden seçilir (anahtarlıktan
  ya da parola).
