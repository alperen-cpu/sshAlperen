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
yetki yoktur. Ağ dinleyicisi açılmaz. Araç köprüyü `XDG_RUNTIME_DIR` olmadan
başlatabilir (Claude masaüstü öyle yapar); soket o zaman `/run/user/<uid>`
altında aranır, dizin kullanıcının değilse ya da başkasına açıksa aranmaz.

**Araçlar.** `host_listele` (yalnızca izin verilen hostlar) ve
`komut_calistir` (host kimliği, komut, süre). Dosya aktarımı sonradan eklendi
(aşağıdaki ek); açık sekmeyi okuma yok.

**İzin katmanları.** Bir komutun çalışması için hepsi gerekir:
1. Tercihler › Yapay zekâ açık (**varsayılan kapalı**; kapalıyken soket yok).
2. Host, izinli hostlar listesinde (başta boş). Liste `settings.toml`dedir:
   cihaza özgüdür, eşitlenmez.
3. Kasa varsa kilidi açık. İstek kasayı açtırmaz.
4. Kullanıcı komutu onay penceresinde görüp onaylar: "Reddet", "Bir kez izin
   ver" ya da süreli izin: 15 dk (varsayılan), 1 saat, 1 gün (yalnızca o host ve o adres; hostun adresi
   değişirse geçersiz). Cevap 5 dakikada gelmezse ret sayılır.

Başta yalnızca 15 dk vardı; kullanıcı uzun işlerde sürekli uygulamaya bakmak
zorunda kaldığı için 1 saat ve 1 gün eklendi. Uzun iznin bedeli, o sürede hiçbir
isteğin önceden görülmemesidir. Kalıcı izin yoktur ve izin diske yazılmaz.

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
İki istisna yanlış alarmı önler: (1) metnin başında, koşulsuz ve bir kez, düz
bir değerle atanan değişken çözülür (`N=/usr/sbin/nginx; $N -t`), sonuç yine
denetlenir; değişkenin değişebileceği her durumda eski kural geçerlidir. (2)
`cat > dosya <<SON` ya da `tee dosya > /dev/null <<SON` gövdesi veridir;
dosya aynı metinde çalıştırılıyorsa, `cat` yeniden tanımlıysa ya da çıktı
başka yere gidiyorsa komut gibi denetlenir. Sonraki bir komutla çalıştırılan
dosya görülmez; `dosya_gonder` ile gönderilen betikte de durum aynıdır.
`case` kalıpları (`*)`) komut sayılmaz; dalların içi ve kalıptaki `$(…)`
denetlenir, çözülemeyen kalıp eski kurala düşer.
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

## Ek: dosya aktarımı
`dosya_gonder` ve `dosya_al`; istek başına tek dosya, en çok 1 GB. Kurallar
`domain::ai_files`, aktarım `model::ai_transfer`; taşıma ADR 0011'deki SFTP'dir.

- Komutla **aynı onay**: bir kez ya da o hosta süreli; tek süreli izin komutu da
  dosyayı da (üzerine yazma dahil) kapsar. Önce her aktarımın ayrı sorulması
  düşünüldü, kullanıcı çok dosyada kullanışsız bulduğu için vazgeçildi. Bedeli:
  o sürede yerel dosyalar da sorulmadan gönderilebilir; aşağıdaki yasaklar ve
  işlem kaydı süreli izinde de geçerlidir. Onaydan önce sunucuya bağlanılmaz.
- Pencerede **çözülmüş yerel yol** (üst dizin bağlantıları izlenmiş) görünür;
  sembolik bağlantının kendisi gönderilmez. Dosya (boy, zaman, inode) onay
  beklerken değişirse aktarım yapılmaz.
- Anahtar/parola tutan bilinen yerler, uygulamanın dizinleri, `/run`, `/proc`,
  `/sys`, `/dev` gönderilemez. Liste eksiksiz olamaz; asıl önlem onaydır (süreli izinde yoktur).
- İndirme var olan dosyanın üzerine yazmaz ve gizli adlara (`~/.bashrc`,
  `~/.config/autostart`) yazmaz: oraya konan dosya sonradan kendiliğinden
  çalışabilir. İnen dosya `0600`dır.
- Göndermede sunucudaki dosya ancak `uzerine_yaz` ile değişir. Yan dosyaya
  yazılıp taşınır; SFTP v3 üzerine taşımadığı için eskisi önce kenara alınır,
  olmazsa geri konur. Bedeli: dosyanın sahibi bağlanan kullanıcı olur.
- Gönderilen bir betik sonra komutla çalıştırılabilir; yasak komut denetimi
  betiğin içini görmez. İki adım da ayrı onaydan geçer (süreli izin hariç).

## Ek: root olarak çalıştırma

Sunuculara root ile değil normal kullanıcıyla bağlanılıp `su` ile geçiliyor;
terminalsiz oturumda parola sorusunu cevaplayan yoktu.

- `komut_calistir`ın `root` seçeneği: uzak komut `env LC_ALL=C /bin/su - root -c
  '…'` olur (`domain::ai_root`). Parola hostun **kasadaki parolasıdır** (kullanıcı
  giriş ve root için aynısını kullanıyor); ayrı root parolası alanı yoktur.
- Parola ssh'ye değil, şifreli bağlantının içinden `su`nun girdisine yazılır:
  argv'ye, ortama, kayda ve araca giden çıktıya girmez. Yalnızca `su` sorunca ve
  **bir kez** gönderilir; kullanıcı zaten root ise `su` sormaz, parola da gitmez.
- Root kabuğu önce rastgele bir işaret yazar: işaretten önceki stderr `su`nundur
  ve atılır, işaret gelmediyse komut çalışmamıştır. Komutun girdisi `/dev/null`dur.
- Host başına ayrıca açılır (`root_hosts`, başta boş). Root izni ayrıdır, en çok 1
  saattir; normal izin onu kapsamaz. Yanlış parolada izin silinir.
- Yasak komutlar aynen geçerlidir.
- Terminalsiz `su`: util-linux `su` parolayı girdiden okur (2.41 ile denendi).
  Terminal şart koşan eski sürümlerde komut çalışmaz, neden araca bildirilir.

Kalan riskler: SSH ve root parolası aynı olduğundan kasa ele geçerse ikisi de
gider. Bağlanan kullanıcının kabuk başlangıç dosyasını (`~/.bashrc`)
değiştirebilen biri `su`yu taklit edip parolayı alabilir; bu, elle `su` yazarken
de böyledir. Normal izinli araç da o dosyayı değiştirebilir: root açık hostta
süreli normal izin bu yüzden dikkatle verilmelidir. Daha dar yetki için sunucuda
komuta özel `sudoers` kuralı önerilir.
