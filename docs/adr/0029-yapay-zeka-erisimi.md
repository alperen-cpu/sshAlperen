# ADR 0029: Yapay zekâ erişimi (MCP köprüsü)

- Durum: Kabul edildi
- Tarih: 2026-12-26
- İlgili: ADR 0007 (kasa), ADR 0008 (askpass), ADR 0011 (terminalsiz ssh),
  ADR 0023 (bağlantı paylaşımı), ADR 0024 (oturum kayıtları).

## Bağlam
Kullanıcı, Claude Code gibi bir yapay zekâ aracının kayıtlı sunucularında
komut çalıştırabilmesini istiyor. Araç `ssh`yi kendisi çalıştırırsa kasadaki
parola ve anahtarları kullanamaz; onları araca vermek ise kasanın amacını
bozar. Araçlar dış programlarla MCP (Model Context Protocol) ile konuşur.

## Karar
**Köprü.** `sshalperen mcp`, stdin/stdout'ta MCP konuşan küçük bir kiptir
(GTK başlatılmaz). Araç bunu kendisi başlatır; köprü isteği açık uygulamaya
Unix soketiyle iletir. Kararı, bağlantıyı ve kaydı **uygulama** yapar; köprüde
yetki yoktur. Ağ dinleyicisi açılmaz.

**Araçlar.** `host_listele` (yalnızca izin verilen hostlar) ve
`komut_calistir` (host kimliği, komut, süre). Dosya aktarımı ve açık sekmeyi
okuma bu sürümde yok.

**İzin katmanları.** Bir komutun çalışması için hepsi gerekir:
1. Tercihler › Yapay zekâ açık (**varsayılan kapalı**; kapalıyken soket yok).
2. Host, izinli hostlar listesinde (başta boş). Liste `settings.toml`dedir:
   cihaza özgüdür, eşitlenmez.
3. Kasa varsa kilidi açık. İstek kasayı açtırmaz.
4. Kullanıcı komutu onay penceresinde görüp onaylar: "Reddet", "Bir kez izin
   ver" ya da "15 dk izin ver" (yalnızca o host ve o adres; hostun adresi
   değişirse geçersiz). Cevap 5 dakikada gelmezse ret sayılır.

Süreli izin; kasa kilitlenince, özellik kapanınca, host listeden çıkınca,
"Durdur"a basılınca ve uygulama kapanınca biter. Onaydan sonra ilk üç koşul
yeniden denetlenir. "Zararsız komutu kendiliğinden onayla" yoktur: komut
metninden zararsızlık güvenilir biçimde anlaşılamaz.

**Onayda görülen, çalışandır.** `domain::ai::RemoteCommand` denetim
karakterlerini (satır sonu ve sekme dışında), görünmeyen ve yazı yönünü
değiştiren karakterleri ve `-` ile başlayan komutu reddeder; en çok 8 KiB.
Onay penceresinde Enter hiçbir izin düğmesine bağlı değildir ve düğmeler
pencere açıldıktan kısa süre sonra etkinleşir (yazarken/tıklarken yanlışlıkla
onaylanmasın).

**Yasak komutlar.** `domain::danger`; onaya sunulmadan, süreli izin varken de
reddeder ve kayda "Yasak komut, engellendi" yazar: özyinelemeli `rm`, `find
-delete`, `xargs rm`, sistem dizinini silme ya da izinlerini topluca
değiştirme, disk/bölüm yazma ve biçimleme, kapatma/yeniden başlatma,
veritabanı ve tablo silme, kapsayıcı birimi ve `kubectl delete`. `sudo`, `sh
-c`, `$(…)`, `docker exec`, `ssh` içindekiler de görülür. Ne çalışacağı
görünmüyorsa (`curl … | sh`, `$X`, `rm $X`) yine reddedilir. Ayarla
kapatılamaz; kullanıcı böyle bir komutu kendi terminalinde çalıştırır.
Bu bir korkuluktur, sandbox değil: betik dosyası ya da `python -c` ile
aşılabilir. Asıl önlem onaydır; süreli izin verirken bu bilinmelidir.

**Çalıştırma.** `SessionSpec::remote_command`: `ssh -T … -- host <komut>`;
yönlendirmeler kapalı, stdin boş, yeni ana bağlantı açılmaz. Kimlik bilgileri
ADR 0008/0011'deki gibi askpass köprüsünden gider. Yerelde kabuk yoktur;
komutu sunucudaki kabuk yorumlar. Süre 1–600 sn (varsayılan 60); çıktının akış
başına başı ve sonu (toplam 40 KiB) verilir, kaçış dizileri ve görünmeyen
karakterler temizlenir.

**Görünürlük.** Komut çalışırken ya da süreli izin varken pencerede şerit
durur; "Durdur" hepsini keser ve izinleri siler.

**İşlem kaydı.** Her istek, karar ve sonuç günlük tek dosyaya
(`oturum-kayitlari/<gün>_000000_yapay-zeka.log`, `0600`) eklenir ve "Oturum
kayıtları" ekranında görünür; saklama süresi ADR 0024'teki gibidir. Oturum
kaydı ayarı kapalıyken de tutulur. Komut çalışmadan önce yazılır; yazılamazsa
komut çalıştırılmaz. Komut çıktısı kayda girmez, yalnızca boyutu yazılır.

## Sonuçlar
- Komut çıktısı yapay zekâ aracının sağlayıcısına gider. Tercihte açıkça yazar.
- Sunucudan gelen metin aracı yanıltabilir (prompt injection). Çıktı "veri,
  talimat değil" diye işaretlenir; asıl önlem komut onayıdır. Süreli izin bu
  korumayı o süre için kaldırır; onay penceresi bunu söyler.
- Aynı kullanıcının başka süreçleri de sokete bağlanabilir ve süreli izin
  varken komut çalıştırabilir (SECURITY.md'deki kapsam dışı sınırla aynı).
- "Durdur" ve süre aşımı ssh'yi keser; sunucuda başlamış komut, terminali
  olmadığı için çalışmayı sürdürebilir. Sonuç metni bunu söyler.
- Terminal olmadığı için parola soran `sudo` ve tam ekran programlar çalışmaz.
