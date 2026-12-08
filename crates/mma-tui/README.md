# mma-tui

A terminal UI (TUI) for the local UFC stats pipeline. It is the single thing you
launch: it reads `data/ufc.db` read-only, loads and serves the fight predictor
in-process, retrains it on demand, and can run the Go scraper.

## Run

From the repo root:

```sh
make dev
```

(The first build compiles `ratatui` and a bundled SQLite, so it is slow; later
builds are fast.)

## What it does

- **Reads** `data/ufc.db` read-only through `mma-data`; it never writes it. The
  Go scraper in `scraper-go/` is the sole writer.
- **Predicts** in-process through `mma-ml`: the trained model
  (`data/predictor.json`) loads on a background thread at startup, so the UI is
  usable immediately, and reloads after every scrape or retrain.
- **Predicts** either a manually selected matchup or the next scraped upcoming
  card from the Predict screen (`^U`), showing per-fight odds, refusals and
  row-level errors. A manual matchup shows each fighter's win probability plus
  an "If X wins" card for **both** fighters: how they win (decision / KO-TKO /
  submission) as a share of their own wins, with their most likely path
  highlighted. Opponents are filtered by the same weight-class rules the
  predictor enforces, and an optional weight-class filter (⇥) narrows both
  slots. Letter commands are held Ctrl+letter chords so typing a name cannot
  fire a shortcut. Quit is Ctrl+C only. On Predict, Ctrl+R opens radar;
  Ctrl+Backspace clears both fighter slots.
- **Trains** the model from the Model screen (⏎ or ^T) in-process, streaming
  each stage and the hold-out report into the loading overlay; ^L reloads the
  model and fight history from disk.
- **Runs** the Go scraper on demand and streams its progress into a log pane.
  Traces: `make telemetry-up`, then `make` (or `./mma`), scrape inside the TUI,
  open http://localhost:16686 (service `mma-scraper`). No extra env vars.

## Loading overlay

While a background job (scrape / train) is running, the loading overlay shows a
braille spinner, elapsed time, a determinate or monotonic progress bar, and the
live log. A scrape also gets a worker panel: what each scraper worker is
fetching and for how long, the current stage's progress and failures, and the
final tally.

## Configuration

Resolved automatically at startup (see `src/config.rs`):

- **Checkout root**: the nearest ancestor directory containing `data/ufc.db`,
  else (nothing scraped yet) the nearest one containing `scraper-go/` and
  `Cargo.toml`, else the current directory.
- **Database**: `$MMA_DB` if set, else `<root>/data/ufc.db`.
- **Model**: `$MMA_MODEL` if set, else `<root>/data/predictor.json`.
- **Scraper**: `$MMA_SCRAPER` if set, else a prebuilt binary in `scraper-go/`
  that is no older than the Go sources (checked at startup), else `go run .`
  there.

If no model has been trained yet, the Model screen says so and offers to train
one; the Predict screen explains why it has no roster.

## Layout

| Path                | Role                                                        |
|---------------------|-------------------------------------------------------------|
| `src/config.rs`     | Path resolution and env overrides.                          |
| `src/engine.rs`     | Loads the predictor in the background and serves it.        |
| `src/jobs.rs`       | Background jobs (scrape, train) streaming into the overlay. |
| `src/scraper.rs`    | Spawns + streams the Go scraper.                            |
| `src/scrape_monitor.rs` | Folds the scraper's `--progress=json` events into worker and stage state. |
| `src/stats_text.rs` | Plain-English stat explanations (the "layman layer").       |
| `src/fuzzy.rs`      | Fuzzy fighter-name narrowing.                               |
| `src/radar.rs`      | Percentile radar overlay data.                              |
| `src/app/`         | App state and update logic, one module per concern: `screen` (the nav stack's screens and menus), `keys` (key interpretation and dispatch), `menus`, `browse` (events, cards, fighter search, profiles), `predict/` (slots, snapshots, upcoming card), `eligibility`, `scrape`, `model`. |
| `src/anim.rs`       | Pure animation generators: spinner, intro, monotonic progress. |
| `src/ui/`           | Per-screen renderers + top-level `draw`; `ui/predict/` splits the Predict screen by pane. |
| `src/main.rs`       | Terminal setup + event loop.                                |

## Tests

`cargo test -p mma-tui` runs the unit tests (each module's tests sit beside it,
in `#[cfg(test)]` modules or a `tests.rs` file) and the PTY end-to-end suite
(`tests/e2e.rs`), which drives the real binary against a seeded temporary
database, a model trained on it and a stub scraper. See
[`tests/fixtures/README.md`](tests/fixtures/README.md).
