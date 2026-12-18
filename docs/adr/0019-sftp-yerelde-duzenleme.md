# ADR 0019: SFTP'de dosyayı yerelde açıp düzenleme

- Durum: Kabul edildi
- Tarih: 2026-12-18
- İlgili: ADR 0011 (SFTP).

## Bağlam
Sunucudaki bir yapılandırma dosyasını düzeltmek için kullanıcı dosyayı
indirip düzenliyor, sonra geri sürüklüyordu. Tuvaldeki sağ tık menüsünde
"↗ Yerelde aç ve düzenle" var.

## Karar
- Tek bir dosya seçiliyken sağ tık menüsünde "Yerelde aç ve düzenle".
  Yerel paneldeki dosya doğrudan açılır.
- Uzak dosya (en çok 64 MiB) `$XDG_RUNTIME_DIR/sshalperen/<pid>/edit/<n>/`
  altına (bellekte, `0700`) **`0600`** izinle indirilir: sunucudaki
  çalıştırma ya da özel bitler gelmez. Ad `safe_local_name`dan geçer.
  `XDG_RUNTIME_DIR` yoksa özellik çalışmaz (kalıcı diske düşülmez).
- Dosya `GtkFileLauncher` ile **uygulama her seferinde sorularak** açılır:
  sunucunun seçtiği ad/uzantı yüzünden kendiliğinden bir program
  (ör. `.desktop`, betik) çalışmasın.
- Kopyanın dizini izlenir (editörlerin "geçici dosyaya yaz + yeniden adlandır"
  kaydı dahil); olaylar 600 ms birleştirilir, boyut/zaman değiştiyse kopya
  sunucuya yazılır ve "“ad” sunucuya kaydedildi" bildirimi çıkar.
- Yazmadan önce sunucudaki dosyanın zamanı ve boyutu indirme/son yüklemeyle
  karşılaştırılır; değiştiyse "Sunucudaki dosya değişti" sorulur
  ("Yükleme" / "Yine de yükle"). Sunucudaki izinler korunur.
- Aynı dosya yeniden açılırsa var olan kopya kullanılır. Kopyalar uygulama
  kapanınca silinir (`store::runtime::cleanup`; çökmeden sonra açılışta).

## Sonuçlar
- Kopya bellekte durduğu için uygulama kapanınca kaydedilmemiş editör
  değişikliği sunucuya gitmez; editör dosyayı yine de kaydedebilir ama
  izleyen yoktur.
- Sunucuya yazma yerinde yapılır (SFTP'de atomik yeniden adlandırma her
  sunucuda yok); bağlantı yazarken koparsa dosya yarım kalabilir (sürükle-
  bırak aktarımıyla aynı).
- Zaman çözünürlüğü saniye: aynı saniyede aynı boyutla yapılan uzak
  değişiklik fark edilmeyebilir.
