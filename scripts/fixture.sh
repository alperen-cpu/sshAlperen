#!/usr/bin/env bash
# Duman testi ve ekran görüntüsü için sahte ev dizini: ~/.ssh/config ve
# hosts.toml örnekleri. Kullanım: source scripts/fixture.sh; make_fixture <dizin>
make_fixture() {
mkdir -p "$1/.ssh" "$1/.config/sshalperen"
chmod 700 "$1/.config/sshalperen"
cat > "$1/.ssh/config" <<'CFG'
Host web-1 web-2
  User deploy
Host db
  HostName db.internal
Host bastion_eu
  Port 2222
CFG
cat > "$1/.config/sshalperen/hosts.toml" <<'TOML'
schema_version = 2
groups = ["Boş grup", "Üretim"]
[hosts.db]
favorite = true
tags = ["pg"]
os = "debian"
[hosts.web-1]
group = "Üretim"
tags = ["http", "prod"]
last_used = 1797500000
os = "ubuntu"
[hosts.bastion_eu]
os = "centos"
[[saved]]
id = 1
label = "Ev sunucusu"
hostname = "192.168.1.10"
user = "root"
port = 2222
identity_file = "~/.ssh/id_ed25519"
jump = "ops@bastion_eu"
group = "Üretim"
tags = ["nas"]
os = "raspbian"
TOML
chmod 600 "$1/.config/sshalperen/hosts.toml"
cat > "$1/.config/sshalperen/snippets.toml" <<'TOML'
schema_version = 1
[[snippets]]
id = 1
name = "Disk durumu"
command = "df -h"
run = true
[[snippets]]
id = 2
name = "Servis günlüğü"
command = "journalctl -u nginx -n 100 --no-pager"
run = false
[[snippets]]
id = 3
name = "Güncelle"
command = "sudo apt update\nsudo apt upgrade -y"
run = false
TOML
chmod 600 "$1/.config/sshalperen/snippets.toml"
}
