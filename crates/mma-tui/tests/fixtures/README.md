# Hermetic E2E fixtures for `mma-tui`

The end-to-end suite (`tests/e2e.rs`) drives the real `mma-tui` binary through
a pseudo-terminal, OFFLINE and DETERMINISTICALLY. Everything it needs is wired
in through env overrides resolved in `src/config.rs`; the product code paths are
unchanged.

| Override      | Points at                                                        |
| ------------- | ---------------------------------------------------------------- |
| `MMA_DB`      | A temporary SQLite database seeded by the test with `mma-data`'s schema-faithful fixtures. |
| `MMA_MODEL`   | A predictor the test trains on that database with `mma-ml` (or a missing file, for the untrained path). |
| `MMA_SCRAPER` | `stub_scraper.sh` in this directory, in place of the Go scraper. |

Expected probabilities are computed by loading the same model through `mma-ml`,
so the tests check that the TUI renders the predictor's answers faithfully.

## `stub_scraper.sh`

Committed executable. Ignores its arguments and writes `--progress=json` events
for two workers, interleaved with plain log lines, with a short sleep between
steps (so the worker panel, streaming and the non-blocking event loop are
observable mid-run), then exits 0. The script itself is the authority on the
exact lines.

## Driving the TUI by hand

```sh
FIX="$(git rev-parse --show-toplevel)/crates/mma-tui/tests/fixtures"
export TERM=xterm-256color
export MMA_SCRAPER="$FIX/stub_scraper.sh"
# Optional: point at another database / model.
# export MMA_DB=/path/to/ufc.db MMA_MODEL=/path/to/predictor.json
cargo run -p mma-tui
```

PTY geometry in the suite is 45 rows x 140 cols. Key encodings: Enter=`\r`,
Esc=`\x1b`, Up=`\x1b[A`, Down=`\x1b[B`, Left=`\x1b[D`, Right=`\x1b[C`,
Tab=`\t`, Ctrl-C=`\x03`.
