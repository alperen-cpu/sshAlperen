# Geliştirme komutları. `make` tek başına hepsini listeler.
#
# Günlük döngü:  make watch   (kaydettikçe clippy; t: test, r: çalıştır)
# İş bitince:    make check   (biçim + lint + test + duman testi + güvenlik denetimi)

.DEFAULT_GOAL := help
CARGO ?= cargo
DEV_CONFIG := $(CURDIR)/target/dev-config
LOG ?= debug

.PHONY: help run run-clean inspect watch release fmt lint test smoke screenshot check audit deny tools clean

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

# --- Kalite ---

fmt: ## Kodu biçimlendir
	$(CARGO) fmt --all

lint: ## clippy (uyarılar hata sayılır)
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings

test: ## Tüm testler
	$(CARGO) test --workspace --locked

smoke: ## Arayüz duman testi: şablonlar, CSS, açılış (GTK uyarısı = hata)
	scripts/smoke.sh

screenshot: ## Arayüz görüntüsü: target/screenshot.png (SCHEME=dark ile koyu)
	scripts/screenshot.sh target/screenshot.png $(or $(SCHEME),light)

check: ## Bir işi bitirmeden önce: biçim + lint + test + smoke + audit + deny
	$(CARGO) fmt --all --check
	@$(MAKE) --no-print-directory lint test smoke audit deny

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
