# MMA Stats Pipeline: root task hub. Run everything from the repo root.
# `make` or `make run` launches the TUI; `make help` lists all targets.

ROOT     := $(shell cd "$$(dirname "$(strip $(MAKEFILE_LIST))")" && pwd)
CARGO    ?= cargo
MANIFEST := $(ROOT)/Cargo.toml
export CARGO_TARGET_DIR := $(ROOT)/target

.DEFAULT_GOAL := run
.PHONY: run dev build test lint e2e train analyze verify clean help telemetry-up telemetry-down telemetry-open run-otel

JAEGER_SCRAPER_URL := http://localhost:16686/search?service=mma-scraper

run: ## Launch the TUI (release binary; rebuilt first when its sources changed)
	@"$(ROOT)/mma"

dev: ## Launch the TUI in debug mode (faster compile, slower runtime)
	$(CARGO) run --manifest-path "$(MANIFEST)" -p mma-tui

build: ## Optimised build: Rust release binaries (TUI + CLI) + Go scraper binary (auto-detected by the TUI)
	$(CARGO) build --release --manifest-path "$(MANIFEST)" --workspace
	cd "$(ROOT)/scraper-go" && go build -o scraper .

test: ## Run ALL test suites: Rust (cargo) + Go (go test)
	$(CARGO) test --manifest-path "$(MANIFEST)" --workspace
	cd "$(ROOT)/scraper-go" && go build ./... && go test ./...

lint: ## Formatting and lints: cargo fmt + clippy, gofmt + go vet
	$(CARGO) fmt --manifest-path "$(MANIFEST)" --all --check
	$(CARGO) clippy --manifest-path "$(MANIFEST)" --workspace --all-targets -- -D warnings
	cd "$(ROOT)/scraper-go" && test -z "$$(gofmt -l .)" && go vet ./...

e2e: ## End-to-end tests: PTY suite + tmux smoke (hermetic, offline)
	$(CARGO) test --manifest-path "$(MANIFEST)" -p mma-tui --test e2e
	bash "$(ROOT)/scripts/tui_smoke.sh"

train: ## Train / retrain the fight-outcome predictor -> data/predictor.json
	$(CARGO) run --release --manifest-path "$(MANIFEST)" -p mma-cli -- train

analyze: ## Fighter archetypes + stat relationships -> data/analysis/ (CSV + SVG)
	$(CARGO) run --release --manifest-path "$(MANIFEST)" -p mma-cli -- analyze

verify: ## Read-only database health + integrity report (exit 1 on a failed check)
	$(CARGO) run --release --manifest-path "$(MANIFEST)" -p mma-cli -- verify

clean: ## Remove build artifacts (Rust target + Go scraper binary)
	$(CARGO) clean --manifest-path "$(MANIFEST)"
	rm -f "$(ROOT)/scraper-go/scraper"

telemetry-up: ## Start local Jaeger (OTLP :4318, UI :16686). Spans persist in telemetry/jaeger-data/.
	docker compose -f "$(ROOT)/telemetry/docker-compose.yml" up -d

telemetry-down: ## Stop Jaeger (keeps telemetry/jaeger-data/; delete that dir to wipe spans)
	docker compose -f "$(ROOT)/telemetry/docker-compose.yml" down

telemetry-open: ## Open Jaeger search for mma-scraper (then click Find Traces)
	@echo "scraper: $(JAEGER_SCRAPER_URL)"
	@echo "If the page still looks empty: the service is pre-selected, click Find Traces."
	@open "$(JAEGER_SCRAPER_URL)" >/dev/null 2>&1 || xdg-open "$(JAEGER_SCRAPER_URL)" >/dev/null 2>&1 || true

run-otel: telemetry-up run ## Start Jaeger, then the TUI. After scrape: make telemetry-open

help: ## Show available targets
	@echo "MMA Stats Pipeline: run any of these from the repo root:"
	@grep -E '^[a-zA-Z_-]+:.*?## .*$$' "$(strip $(MAKEFILE_LIST))" | sort | awk 'BEGIN{FS=":.*?## "}{printf "  make %-16s %s\n", $$1, $$2}'
