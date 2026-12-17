# ADR 0014: Kartlarda host erişilebilirliği

- Durum: Kabul edildi
- Tarih: 2026-12-17
- İlgili: SECURITY ilke 5 (ağ), ADR 0004 (ssh config tek kaynak), ADR 0006.

## Bağlam
Yüzlerce hostu olan kullanıcı, bağlanmadan önce hangi sunucunun açık
olduğunu görmek istiyor (Termius benzeri bir "açık/kapalı" noktası). Bunun
için uygulamanın, kullanıcı bağlanmadan hostlara ağ üzerinden bakması
gerekir. Bu, SECURITY ilke 5'teki "kullanıcının açtığı bağlantılar dışında
ağa çıkmaz" kuralına yeni bir istisnadır.

## Karar
- **Yalnızca TCP bağlantısı:** hostun SSH portuna (`Port`, yoksa 22)
  `gio::SocketClient` ile bağlantı kurulur ve hemen kapatılır. Tek bir bayt
  bile gönderilmez; SSH el sıkışması, kimlik doğrulama, ssh süreci yoktur.
  Bağlantı kabul edildiyse yeşil, reddedildi/zaman aşımı/ad çözülemediyse
  kırmızı nokta. Bakılmamış host noktasızdır.
- **Proxy arkasındaki hostlara bakılmaz:** `ProxyJump`, `ProxyCommand`
  (değeri okunmaz, yalnızca var olduğu işaretlenir) ya da atlama sunucusu olan
  kayıtlı hostlar ve adında `%` belirteci olan config hostları için nokta
  yoktur. Doğrudan bakmak onları yanlışlıkla "kapalı" gösterirdi. Karar saf
  koddadır: `domain::reach::ProbeTarget`.
- **Adres doğrulanır:** `HostName` `domain::validate::Hostname`ten geçer;
  geçmeyen hosta bakılmaz.
- **Sistem proxy'si kullanılmaz** (`set_enable_proxy(false)`): host adları
  bir proxy sunucusuna gitmez.
- **Sıklık:** açılıştan 3 sn sonra, sonra 10 dakikada bir; yeni eklenen ya da
  adresi değişen host hemen. Aynı anda en çok 16 bağlantı, 5 sn zaman aşımı.
- **Kapatılabilir:** Tercihler → Hostlar → "Erişilebilirliği göster"
  (`[hosts] reachability`, varsayılan açık). Kapatılınca bekleyen denemeler
  bırakılır, sonuçlar silinir. Sonuçlar diske yazılmaz, günlüğe yazılmaz.
- Test kiplerinde (duman, ekran görüntüsü, performans; sahte hostlar) hiç
  çalışmaz.

## Sonuçlar
- SECURITY ilke 5'e istisna eklendi. Hostların sshd günlüğünde (ve
  fail2ban gibi araçlarda) bu makineden 10 dakikada bir
  "Connection closed … [preauth]" / "did not receive identification string"
  satırı görülebilir. Bu kimlik doğrulama denemesi değildir; çoğu fail2ban
  kuralı saymaz, ama sıkı kurallar sayabilir. Rahatsız eden kullanıcı ayarı
  kapatır.
- Ad çözümü sistem çözücüsüyle yapılır: DNS sunucusu host adlarını görür
  (ssh bağlantısında da görür).
- Port açık olsa da SSH ile bağlanılabileceği garanti değildir (kimlik,
  host anahtarı); nokta yalnızca "port cevap veriyor" demektir.
