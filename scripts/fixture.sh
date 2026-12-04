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
[hosts.web-1]
group = "Üretim"
tags = ["http", "prod"]
[[saved]]
id = 1
label = "Ev sunucusu"
hostname = "192.168.1.10"
user = "root"
port = 2222
group = "Üretim"
tags = ["nas"]
TOML
chmod 600 "$1/.config/sshalperen/hosts.toml"
}
