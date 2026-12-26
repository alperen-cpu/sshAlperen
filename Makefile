# Geliştirme komutları. `make` tek başına hepsini listeler.
#
# Günlük döngü:  make watch   (kaydettikçe clippy; t: test, r: çalıştır)
# İş bitince:    make check   (biçim + lint + test + duman testi + güvenlik denetimi)

.DEFAULT_GOAL := help
CARGO ?= cargo
DEV_CONFIG := $(CURDIR)/target/dev-config
LOG ?= debug

.PHONY: help run run-clean inspect watch release fmt lint test keyring-test smoke perf screenshot check audit install uninstall deb deny tools clean publish

help: ## Komutları listele
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) \
		| awk 'BEGIN {FS = ":.*## "}; {printf "  \033[36m%-10s\033[0m %s\n", $$1, $$2}'

# --- Çalıştırma ---

run: ## Geliştirme sürümünü çalıştır (günlük düzeyi: LOG=debug)
	SSHALPEREN_LOG=$(LOG) $(CARGO) run -p sshalperen

run-clean: ## Gerçek ayarlara dokunmadan, ayrı bir ayar diziniyle çalıştır
	mkdir -p $(DEV_CONFIG) && chmod 700 $(DEV_CONFIG)
	XDG_CONFIG_HOME=$(DEV_CONFIG) SSHALPEREN_LOG=$(LOG) $(CARGO) run -p sshalperen

inspect: ## GTK Inspector ile çalıştır: arayüz ve CSS üzerinde canlı çalışma
	GTK_DEBUG=interactive SSHALPEREN_LOG=$(LOG) $(CARGO) run -p sshalperen

watch: ## Kaydettikçe arka planda kontrol (bacon; make tools ile kurulur)
	@command -v bacon >/dev/null || { echo "bacon yok: make tools"; exit 1; }
	bacon

release: ## Optimize derleme: target/release/sshalperen
	$(CARGO) build --release --locked

# --- Kurulum ---
# Kullanıcıya kurulum (sudo gerekmez): ~/.local altına. Uygulama menüsünde görünür.
PREFIX ?= $(HOME)/.local
APP_ID := io.github.alperen_cpu.SshAlperen

install: release ## Kullanıcıya kur: ~/.local (uygulama menüsünde görünür)
	install -Dm755 target/release/sshalperen $(PREFIX)/bin/sshalperen
	sed "s|@BINDIR@|$(PREFIX)/bin|" data/$(APP_ID).desktop.in \
		| install -Dm644 /dev/stdin $(PREFIX)/share/applications/$(APP_ID).desktop
	install -Dm644 data/icons/$(APP_ID).svg $(PREFIX)/share/icons/hicolor/scalable/apps/$(APP_ID).svg
	-update-desktop-database -q $(PREFIX)/share/applications
	-gtk-update-icon-cache -q -t -f $(PREFIX)/share/icons/hicolor
	@echo "Kuruldu: $(PREFIX)/bin/sshalperen"

uninstall: ## Kullanıcı kurulumunu kaldır (ayarlar ve hosts.toml kalır)
	rm -f $(PREFIX)/bin/sshalperen \
		$(PREFIX)/share/applications/$(APP_ID).desktop \
		$(PREFIX)/share/icons/hicolor/scalable/apps/$(APP_ID).svg
	-update-desktop-database -q $(PREFIX)/share/applications

publish: ## Sürüm yayımla: imzalı .deb ve program, v<sürüm> etiketi, GitHub Release (ADR 0012)
	scripts/release.sh

deb: ## .deb paketi: target/sshalperen_<sürüm>_<mimari>.deb
	scripts/build-deb.sh

# --- Kalite ---

fmt: ## Kodu biçimlendir
	$(CARGO) fmt --all

lint: ## clippy (uyarılar hata sayılır)
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings

test: ## Tüm testler
	$(CARGO) test --workspace --exclude sshalperen --locked
	# Sırayla: GLib türleri ilk kez birçok iş parçacığından aynı anda kaydedilirse
	# GLib kendi içinde kilitlenebiliyor (yalnızca testlerde olur; ~300'de bir).
	$(CARGO) test -p sshalperen --locked -- --test-threads=1

keyring-test: ## Ana parolayı hatırlama testi (geçici gnome-keyring; ADR 0010)
	scripts/keyring-test.sh

smoke: ## Arayüz duman testi: şablonlar, CSS, açılış (GTK uyarısı = hata)
	scripts/smoke.sh

perf: ## Performans testi: 1000 sahte hostla arayüz akıcı mı (HOSTS=n ile değiştir)
	PERF_HOSTS=$(or $(HOSTS),1000) scripts/perf.sh

screenshot: ## Arayüz görüntüsü: target/screenshot.png (SCHEME=dark ile koyu)
	scripts/screenshot.sh target/screenshot.png $(or $(SCHEME),light)

check: ## Bir işi bitirmeden önce: biçim + lint + test + smoke + perf + audit + deny
	$(CARGO) fmt --all --check
	@$(MAKE) --no-print-directory lint test smoke perf audit deny

audit: ## Bağımlılıklarda bilinen güvenlik açığı (RustSec)
	@command -v cargo-audit >/dev/null || { echo "cargo-audit yok: make tools"; exit 1; }
	$(CARGO) audit

deny: ## Bağımlılık politikası: açıklar, lisanslar, kaynaklar (deny.toml)
	@command -v cargo-deny >/dev/null || { echo "cargo-deny yok: make tools"; exit 1; }
	$(CARGO) deny check

# --- Kurulum ---

tools: ## Geliştirme araçlarını kur: bacon, cargo-audit, cargo-deny
	$(CARGO) install --locked bacon cargo-audit cargo-deny

clean: ## Derleme çıktılarını sil
	$(CARGO) clean
