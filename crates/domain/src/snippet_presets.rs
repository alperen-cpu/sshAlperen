//! Hazır parçacıklar: sistem, ağ ve DevOps işlerinde sık kullanılan komutlar
//! (Parçacıklar › Hazır parçacıklar…). Kullanıcı seçtiklerini kendi
//! kütüphanesine ekler; ekledikten sonra sıradan parçacıktır.
//!
//! Kural: yalnızca **salt okunur** komutlar "hemen çalıştır"dır (Enter de
//! gönderilir). Bir şeyi değiştiren (yeniden başlatma, temizlik, yükseltme)
//! komutlar yalnızca yazılır: kullanıcı bakıp Enter'a kendisi basar.
//! Değişen yerler `{{hedef}}` gibi değişkendir (`snippet::variables`);
//! seçilince değerleri sorulur, doldurulmuş komut gönderilir.

use crate::snippet::{SnippetDraft, SnippetError};

/// Bir hazır komut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    pub command: &'static str,
    /// Salt okunur: Enter da gönderilir (değişkenler doldurulduktan sonra).
    pub run: bool,
}

impl Preset {
    pub fn draft(&self) -> Result<SnippetDraft, SnippetError> {
        SnippetDraft::new(self.name, self.command, self.run)
    }
}

/// Bir kategori.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresetGroup {
    pub title: &'static str,
    pub description: &'static str,
    pub presets: &'static [Preset],
}

const fn run(name: &'static str, command: &'static str) -> Preset {
    Preset {
        name,
        command,
        run: true,
    }
}

const fn type_only(name: &'static str, command: &'static str) -> Preset {
    Preset {
        name,
        command,
        run: false,
    }
}

/// Tüm kategoriler, gösterim sırasıyla.
pub const GROUPS: &[PresetGroup] = &[
    PresetGroup {
        title: "Sistem",
        description: "Kaynak kullanımı, süreçler, disk",
        presets: &[
            run(
                "Sistem özeti",
                "hostnamectl 2>/dev/null || uname -a; uptime",
            ),
            run("İşletim sistemi sürümü", "cat /etc/os-release"),
            run("Disk kullanımı", "df -hT -x tmpfs -x devtmpfs -x squashfs"),
            run("Bellek kullanımı", "free -h"),
            run("Yük ve çekirdek sayısı", "nproc; cat /proc/loadavg"),
            run(
                "En çok CPU kullanan süreçler",
                "ps aux --sort=-%cpu | head -15",
            ),
            run(
                "En çok bellek kullanan süreçler",
                "ps aux --sort=-%mem | head -15",
            ),
            run(
                "Bu dizinde en büyük klasörler",
                "du -xh --max-depth=1 . 2>/dev/null | sort -rh | head -20",
            ),
            run(
                "Bu dizinde 100 MB'tan büyük dosyalar",
                "find . -xdev -type f -size +100M -exec ls -lh {} + 2>/dev/null | sort -k5 -rh | head -20",
            ),
            run("Dolu inode'lar", "df -i -x tmpfs -x devtmpfs -x squashfs"),
            run("Açık oturumlar ve son girişler", "w; last -n 10"),
            run(
                "Yeniden başlatma gerekli mi",
                "if [ -f /var/run/reboot-required ]; then cat /var/run/reboot-required*; else echo 'Yeniden başlatma gerekmiyor'; fi",
            ),
        ],
    },
    PresetGroup {
        title: "Ağ",
        description: "Adresler, portlar, DNS, bağlantı testleri",
        presets: &[
            run("IP adresleri", "ip -br addr"),
            run("Yönlendirme tablosu", "ip route"),
            run("Komşu (ARP) tablosu", "ip neigh"),
            run("Arayüz istatistikleri", "ip -s link"),
            run("Dinleyen portlar", "sudo ss -tulpn"),
            run("Kurulu bağlantılar", "ss -tunp state established"),
            run(
                "DNS sunucuları",
                "resolvectl status 2>/dev/null || cat /etc/resolv.conf",
            ),
            run("Dışarıdan görünen IP", "curl -s https://ifconfig.me; echo"),
            run("DNS sorgusu", "dig +short {{alan_adı}}"),
            run("Ping (4 paket)", "ping -c 4 {{hedef}}"),
            run("Yol izleme", "tracepath -n {{hedef}}"),
            run("MTR raporu", "mtr -rwc 10 {{hedef}}"),
            run("Port açık mı", "nc -zv -w 3 {{hedef}} {{port}}"),
            run("HTTP yanıt başlıkları", "curl -sSI https://{{alan_adı}}"),
            run(
                "HTTP süre dökümü",
                "curl -o /dev/null -s -w 'dns: %{time_namelookup}  bağlan: %{time_connect}  tls: %{time_appconnect}  ilk bayt: %{time_starttransfer}  toplam: %{time_total}  kod: %{http_code}\\n' https://{{alan_adı}}",
            ),
            run(
                "TLS sertifikası ve bitiş tarihi",
                "echo | openssl s_client -connect {{alan_adı}}:443 -servername {{alan_adı}} 2>/dev/null | openssl x509 -noout -subject -issuer -dates",
            ),
            type_only(
                "Paket yakala (port)",
                "sudo tcpdump -ni any port {{port}} -c 50",
            ),
            run(
                "Güvenlik duvarı kuralları",
                "sudo nft list ruleset 2>/dev/null || sudo iptables -L -n -v",
            ),
        ],
    },
    PresetGroup {
        title: "Servisler ve günlükler",
        description: "systemd, journalctl, çekirdek mesajları",
        presets: &[
            run("Başarısız servisler", "systemctl --failed --no-pager"),
            run(
                "Çalışan servisler",
                "systemctl list-units --type=service --state=running --no-pager",
            ),
            run("Zamanlayıcılar", "systemctl list-timers --no-pager"),
            run("Servis durumu", "systemctl status {{servis}} --no-pager"),
            type_only(
                "Servisi yeniden başlat",
                "sudo systemctl restart {{servis}}",
            ),
            run(
                "Servis günlüğü (son 100)",
                "journalctl -u {{servis}} -n 100 --no-pager",
            ),
            run("Servis günlüğünü izle", "journalctl -u {{servis}} -f"),
            run(
                "Bu açılıştaki hatalar",
                "journalctl -p err -b --no-pager | tail -50",
            ),
            run("Çekirdek mesajları", "sudo dmesg -T | tail -50"),
            run("Günlüklerin disk kullanımı", "journalctl --disk-usage"),
            run(
                "Bugünkü başarısız SSH girişleri",
                "sudo journalctl _COMM=sshd --since today --no-pager | grep -Ei 'failed|invalid' | tail -30",
            ),
        ],
    },
    PresetGroup {
        title: "Docker",
        description: "Konteynerler, günlükler, compose",
        presets: &[
            run(
                "Çalışan konteynerler",
                "docker ps --format 'table {{.Names}}\\t{{.Image}}\\t{{.Status}}\\t{{.Ports}}'",
            ),
            run("Tüm konteynerler", "docker ps -a"),
            run("Konteyner kaynak kullanımı", "docker stats --no-stream"),
            run("Docker disk kullanımı", "docker system df"),
            run(
                "Konteyner günlüğü",
                "docker logs --tail 100 -f {{konteyner}}",
            ),
            type_only("Konteynere bağlan", "docker exec -it {{konteyner}} sh"),
            type_only("Konteyneri yeniden başlat", "docker restart {{konteyner}}"),
            type_only("Kullanılmayanları temizle", "docker system prune"),
            run("Compose durumu", "docker compose ps"),
            type_only("Compose günlükleri", "docker compose logs --tail 100 -f"),
            type_only(
                "Compose güncelle ve başlat",
                "docker compose pull && docker compose up -d",
            ),
        ],
    },
    PresetGroup {
        title: "Kubernetes",
        description: "kubectl ile podlar, olaylar, dağıtımlar",
        presets: &[
            run("Bağlamlar", "kubectl config get-contexts"),
            run("Düğümler", "kubectl get nodes -o wide"),
            run("Tüm podlar", "kubectl get pods -A -o wide"),
            run(
                "Sorunlu podlar",
                "kubectl get pods -A --field-selector=status.phase!=Running,status.phase!=Succeeded",
            ),
            run(
                "Son olaylar",
                "kubectl get events -A --sort-by=.lastTimestamp | tail -30",
            ),
            run(
                "Kaynak kullanımı",
                "kubectl top nodes; kubectl top pods -A --sort-by=memory | head -20",
            ),
            run(
                "Pod günlüğü",
                "kubectl logs -f --tail=100 -n {{namespace}} {{pod}}",
            ),
            run(
                "Pod ayrıntısı",
                "kubectl describe pod -n {{namespace}} {{pod}}",
            ),
            type_only(
                "Pod içine gir",
                "kubectl exec -it -n {{namespace}} {{pod}} -- sh",
            ),
            type_only(
                "Deployment yeniden başlat",
                "kubectl rollout restart deployment/{{deployment}} -n {{namespace}}",
            ),
            run(
                "Rollout durumu",
                "kubectl rollout status deployment/{{deployment}} -n {{namespace}}",
            ),
            type_only(
                "Servise port yönlendir",
                "kubectl port-forward -n {{namespace}} svc/{{servis}} 8080:80",
            ),
        ],
    },
    PresetGroup {
        title: "Web sunucusu",
        description: "nginx, erişim günlüğü, sertifikalar",
        presets: &[
            run("Nginx yapılandırma testi", "sudo nginx -t"),
            type_only(
                "Nginx'i yeniden yükle",
                "sudo nginx -t && sudo systemctl reload nginx",
            ),
            run(
                "Erişim günlüğünü izle",
                "sudo tail -f /var/log/nginx/access.log",
            ),
            run(
                "En çok istek atan IP'ler",
                "sudo awk '{print $1}' /var/log/nginx/access.log | sort | uniq -c | sort -rn | head -20",
            ),
            run(
                "HTTP durum kodları",
                "sudo awk '{print $9}' /var/log/nginx/access.log | sort | uniq -c | sort -rn",
            ),
            run("Certbot sertifikaları", "sudo certbot certificates"),
        ],
    },
    PresetGroup {
        title: "Paketler ve güvenlik",
        description: "Güncellemeler, yetkiler, giriş denemeleri",
        presets: &[
            run(
                "Yükseltilebilir paketler (APT)",
                "sudo apt update && apt list --upgradable",
            ),
            type_only("Paketleri yükselt (APT)", "sudo apt upgrade"),
            run("Yükseltilebilir paketler (DNF)", "sudo dnf check-update"),
            run("Sudo yetkisi olanlar", "getent group sudo wheel"),
            run("Son başarısız girişler", "sudo lastb -n 20"),
            run("Fail2ban SSH durumu", "sudo fail2ban-client status sshd"),
        ],
    },
];

/// Toplam hazır komut sayısı.
pub fn count() -> usize {
    GROUPS.iter().map(|g| g.presets.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_presets_are_valid_snippets() {
        for group in GROUPS {
            assert!(!group.presets.is_empty(), "{}", group.title);
            for preset in group.presets {
                assert!(preset.draft().is_ok(), "{}: {}", group.title, preset.name);
            }
        }
        assert!(count() >= 60);
    }

    #[test]
    fn names_and_commands_are_unique() {
        let mut names = std::collections::HashSet::new();
        let mut commands = std::collections::HashSet::new();
        for preset in GROUPS.iter().flat_map(|g| g.presets) {
            assert!(names.insert(preset.name), "aynı ad: {}", preset.name);
            assert!(
                commands.insert(preset.command),
                "aynı komut: {}",
                preset.command
            );
        }
    }

    /// Bir şeyi değiştiren komut kendiliğinden çalışmaz.
    #[test]
    fn changes_never_run() {
        let changes = [
            "restart", "reload", "prune", "upgrade", "up -d", "exec -it", "kill",
        ];
        for preset in GROUPS.iter().flat_map(|g| g.presets) {
            let risky = changes.iter().any(|c| preset.command.contains(c));
            assert!(!(risky && preset.run), "çalışmamalı: {}", preset.name);
        }
    }

    /// Eski BÜYÜK HARFLİ yer tutucular kalmadı; her `{{…}}` ya geçerli bir
    /// değişken ya da Go şablonudur (`{{.Names}}`).
    #[test]
    fn placeholders_are_variables() {
        let old = [
            "HEDEF",
            "ALAN.ADI",
            "SERVIS",
            "KONTEYNER",
            "NAMESPACE",
            "DEPLOYMENT",
        ];
        let mut with_vars = 0;
        for preset in GROUPS.iter().flat_map(|g| g.presets) {
            assert!(
                !old.iter().any(|p| preset.command.contains(p)),
                "eski yer tutucu: {}",
                preset.name
            );
            let vars = crate::snippet::variables(preset.command);
            let braces = preset.command.matches("{{").count();
            let templates = preset.command.matches("{{.").count();
            let uses: usize = vars
                .iter()
                .map(|v| preset.command.matches(&format!("{{{{{v}}}}}")).count())
                .sum();
            assert_eq!(braces, uses + templates, "bozuk değişken: {}", preset.name);
            with_vars += usize::from(!vars.is_empty());
        }
        assert!(with_vars >= 15);
    }
}
