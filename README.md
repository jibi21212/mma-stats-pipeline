# MMA Stats Pipeline

![License: MIT + Commons Clause](https://img.shields.io/badge/license-MIT%20%2B%20Commons%20Clause%20(no--sell)-blue.svg)
![Go 1.26+](https://img.shields.io/badge/Go-1.26+-00ADD8.svg)
![Rust](https://img.shields.io/badge/Rust-stable-DEA584.svg)

A local, end-to-end toolkit for UFC fight statistics. A concurrent Go scraper
pulls fighter, event, and fight data from [ufcstats.com](http://ufcstats.com)
into one SQLite file; a Rust workspace trains and serves a fight-outcome
predictor, finds fighter archetypes and mines stat relationships; and a Rust
terminal UI ties it all together as a single control center. Everything runs on
your machine - point it at a database, scrape, analyse, and run matchups from
one screen.

![MMA Stats Pipeline TUI](docs/images/tui-demo.gif)

## Features

- **Concurrent, incremental scraper** - pulls fighters, events, and fights from
  [ufcstats.com](http://ufcstats.com). After the first run it only fetches what's
  new, throttles its own requests, and clears the site's bot-check automatically.
- **Live scraper view** - while a scrape runs, the TUI shows every worker: what it
  is fetching and for how long, plus each stage's progress and the final tally.
- **Fight-outcome predictor** - estimates the odds of one fighter beating another,
  at around 60-65% accuracy on held-out fights. You can also:
  - compare fighters at **any point in their career** - their latest form, their
    **prime** (their estimated peak), or a specific past fight;
  - see **win-by-method odds** - decision / KO-TKO / submission - as a breakdown
    that adds up to 100%;
  - predict every fight on the next scraped upcoming card from the TUI.
- **Fighter archetypes** - groups fighters by fighting style and labels each with a
  readable name (e.g. *takedown-heavy grappler / control-time dominant*).
- **Stat relationships** - correlations and association rules between fighter
  stats, with SVG charts.
- **Terminal UI** - the main way to use the project: fuzzy fighter search, the
  predictor, plain-English stat explanations, training from the Model screen, and
  an animated loading screen.

## Architecture

```
  you ── launch ─▶  mma  (Rust TUI, crates/mma-tui/)
              │ runs on demand │ reads directly  │ trains + predicts
              │ (live progress)▼ (read-only)     ▼ in-process
              ▼                ┌──────────────┐  ┌──────────────┐
   scrape ──▶ ┌─────────────┐─▶│  data/ufc.db │─▶│    mma-ml    │
   ufcstats   │  Go scraper │  │   (SQLite)   │  │ (Rust crate) │
              │ (scraper-go)│  └──────────────┘  └──────────────┘
              └─────────────┘
```

You launch one thing - the terminal UI. It runs the scraper when you want fresh
data (reading its `--progress=json` events for the live worker view), reads the
shared SQLite database directly (read-only, through `mma-data`), and trains and
runs the predictor in-process through `mma-ml`. The scraper is the only part that
writes the database. `data/ufc.db` itself is gitignored, not checked into the
repo - run the scraper (or scrape from the TUI) to build your own local copy. The
schema everything relies on is documented in
[docs/SCHEMA_CONTRACT.md](docs/SCHEMA_CONTRACT.md); its DDL lives in one file,
`scraper-go/internal/store/schema.sql`, which the Rust side compiles in.

## Tech stack & requirements

| Component | Language / runtime | Key libraries |
|---|---|---|
| `scraper-go/` | Go 1.26+ (no CGO) | goquery, `golang.org/x/time`, `modernc.org/sqlite` |
| `crates/mma-data` | Rust (stable) | rusqlite (bundled SQLite) |
| `crates/mma-ml` | Rust (stable) | nalgebra, rand_chacha, serde, plotters (SVG), csv |
| `crates/mma-tui` | Rust (stable) | ratatui, crossterm, fuzzy-matcher |
| `crates/mma-cli` | Rust (stable) | clap |
| storage | SQLite (WAL) | shared `data/ufc.db` (gitignored, built locally) |

The trained predictor lives at `data/predictor.json` (gitignored); train it from
the TUI's Model screen or with `make train`. On macOS the toolchains install in one
line:

```sh
brew install git rust go
```

With Nix, `nix develop` in this repo provides the Rust toolchain (Go comes from
your machine).

## Installation

Both methods build from source and install into a user-writable location.

### Option A - curl \| sh (macOS / Linux)

```sh
curl -fsSL https://raw.githubusercontent.com/jibi21212/mma-stats-pipeline/main/install.sh | sh
mma
```

Clones into `~/.local/share/mma-stats-pipeline` (override with `$MMA_HOME`), builds
from source, and symlinks the `mma` launcher into `~/.local/bin`. Re-running updates
the install.

### Option B - from a clone (development)

```sh
git clone https://github.com/jibi21212/mma-stats-pipeline.git
cd mma-stats-pipeline
./mma          # first run builds from source, then launches
```

Run `scripts/setup.sh --install-deps` to let the setup `brew install` any missing
toolchains on macOS.

## Usage

The TUI is the control center - from one screen you can scrape, train or reload
the model, search fighters, and run predictions. From the repo root:

```sh
./mma          # launch the TUI (builds first when sources changed)
make run       # same thing
make help      # list every task
```

Other root tasks:

```sh
make dev       # launch the TUI in debug mode (faster compile)
make build     # optimised Rust binaries + Go scraper binary
make train     # train / retrain the fight-outcome predictor -> data/predictor.json
make analyze   # fighter archetypes + stat relationships -> data/analysis/
make verify    # read-only database health and integrity report
make test      # all suites: Rust (cargo) + Go (go test)
make lint      # cargo fmt + clippy, gofmt + go vet
make e2e       # end-to-end tests (PTY suite + tmux smoke; offline)
make clean     # remove build artifacts
```

### Run components individually (advanced)

```sh
# Scrape into ../data/ufc.db (incremental by default; --full re-fetches everything)
cd scraper-go && go run .

# Train the predictor, then run a matchup (try --as-of-a prime / --as-of-b prime)
cargo run --release -p mma-cli -- train
cargo run --release -p mma-cli -- predict "Israel Adesanya" "Robert Whittaker"
cargo run --release -p mma-cli -- timeline "Israel Adesanya"

# Archetypes + relationships -> data/analysis/ (CSV tables + SVG charts)
cargo run --release -p mma-cli -- analyze --k 6

# Database health, and latency percentiles from a scrape's span dump
cargo run --release -p mma-cli -- verify
cargo run --release -p mma-cli -- spans telemetry/runs/tui-scraper.jsonl
```

`mma-cli --help` and `go run . --help` list every flag.

## Project structure

```
mma-stats-pipeline/
├── mma                      Launcher: builds when needed, then starts the TUI
├── Makefile                 Root task hub (run / build / test / train / …)
├── install.sh               curl | sh installer
├── flake.nix                Nix dev shell (Rust toolchain)
├── crates/                  Cargo workspace
│   ├── mma-data/            Read-only database access (schema types, queries, integrity)
│   ├── mma-ml/              Predictor training + serving, style analysis
│   ├── mma-tui/             The terminal UI
│   └── mma-cli/             train / predict / timeline / analyze / verify / spans
├── scraper-go/              Go scraper - sole writer of data/ufc.db
├── data/ufc.db              Shared SQLite database (gitignored, built locally)
├── data/predictor.json      Trained predictor (gitignored)
├── data/analysis/           Style-analysis outputs (gitignored)
├── scripts/                 setup.sh, dev-shell.sh, tui_smoke.sh
├── telemetry/               Local Jaeger compose file; span dumps land in runs/
└── docs/SCHEMA_CONTRACT.md  DB contract + value conventions
```

## Data & schema

`data/ufc.db` holds four tables - `fighters`, `events`, `fights`, `round_stats`.
Conventions: percentages are stored as `0..1` fractions, height/reach in inches,
weight in lbs, times in seconds, dates as ISO `YYYY-MM-DD`. The DDL is
[schema.sql](scraper-go/internal/store/schema.sql); the full conventions are in
[docs/SCHEMA_CONTRACT.md](docs/SCHEMA_CONTRACT.md).

## Tests

The repo's `flake.nix` pins the Rust toolchain (rustc, cargo, clippy, rustfmt,
nextest); Go comes from your machine. With Nix, run any command inside that shell,
e.g. `nix develop -c make test`.

```sh
make test                                    # everything
cargo test --workspace                       # Rust (unit, integration, PTY e2e)
cd scraper-go && go test ./...               # Go (offline fixtures + live-page captures)
make e2e                                     # PTY suite + tmux smoke
```

Every suite uses its own fixtures (seeded temporary databases, a model trained on
them, captured pages, a stub scraper), so no scraped data or network is required.

## Documentation

- [scraper-go/README.md](scraper-go/README.md) - Go scraper: build, run, flags, progress events, anti-bot handling.
- [crates/mma-tui/README.md](crates/mma-tui/README.md) - terminal UI internals.
- [docs/SCHEMA_CONTRACT.md](docs/SCHEMA_CONTRACT.md) - the shared schema every component relies on.

## Acknowledgements

Fight data is scraped from [ufcstats.com](http://ufcstats.com) for personal,
non-commercial analysis.

## License

[MIT License](https://opensource.org/license/mit) with the
[Commons Clause](https://commonsclause.com/) - see [LICENSE](LICENSE). You're free
to use, copy, and modify this, but you may **not sell** the software or a paid
product/service whose value derives substantially from it. (This makes the project
*source-available*, not OSI open-source.)
