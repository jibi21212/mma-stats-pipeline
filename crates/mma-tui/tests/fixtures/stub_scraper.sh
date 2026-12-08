#!/usr/bin/env bash
# Hermetic STUB for the Go scraper (drop-in for the real scraper binary).
#
# Point the TUI at this via MMA_SCRAPER=<abs path to this file> so the Scrape
# screen runs OFFLINE and DETERMINISTICALLY with no network and no DB writes.
#
# It IGNORES all args (the TUI appends --progress=json and --full / --limit N /
# --rate R) and writes what the real scraper would with --progress=json: JSON
# progress events (scraper-go/internal/progress) interleaved with plain log
# lines, then exits 0. It always emits the JSON events, which the TUI routes to
# the worker panel; the plain lines go to the log.
#
# STREAMING IS OBSERVABLE BY DESIGN: a small sleep between steps makes the run
# take a beat (~1.5s), so the e2e / tmux tests can catch the mid-run state:
# busy workers, a still-advancing spinner, lines arriving progressively.

set -euo pipefail

# Per-step delay (seconds). Override with MMA_STUB_SCRAPER_DELAY.
DELAY="${MMA_STUB_SCRAPER_DELAY:-0.3}"

busy() { echo "{\"type\":\"worker\",\"worker\":$1,\"state\":\"busy\",\"job\":\"$2\",\"label\":\"$3\"}"; }
idle() { echo "{\"type\":\"worker\",\"worker\":$1,\"state\":\"idle\"}"; }
saved() {
    echo "{\"type\":\"count\",\"stage\":\"events\",\"done\":$1,\"failed\":0,\"total\":3}"
    echo "saved event $1/3"
}

echo '{"type":"start","workers":2,"mode":"incremental"}'
echo "scanning events..."
echo '{"type":"stage","stage":"events","total":3}'
busy 0 fight "UFC Stub Night · bout 1/2"
busy 1 fight "UFC Stub Night · bout 2/2"
sleep "$DELAY"
idle 0
idle 1
saved 1
busy 0 event "event #2"
sleep "$DELAY"
idle 0
saved 2
busy 0 fight "UFC Stub Finale · bout 1/1"
sleep "$DELAY"
idle 0
saved 3
sleep "$DELAY"
echo '{"type":"finish","fighters_new":0,"fighters_refreshed":0,"fighters_skipped":0,"fighters_failed":0,"events_new":3,"events_refreshed":0,"events_rejected":0,"events_skipped":0,"events_failed":0,"elapsed_ms":1200}'
echo "done"

exit 0
