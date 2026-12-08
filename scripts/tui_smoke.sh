#!/usr/bin/env bash
# =============================================================================
# tui_smoke.sh: black-box SMOKE test for the MMA TUI (mma-tui).
#
# WHAT THIS IS
#   A language-agnostic, end-to-end "drive it in a subshell and assert" harness.
#   The TUI is PURELY INTERACTIVE (no CLI args), so we drive it through a real
#   pseudo-terminal using tmux: `send-keys` to feed input, `capture-pane` to read
#   the rendered screen, then `grep` to assert on what the user would see.
#
# This drives the REDESIGNED UX (see the locked spec), NOT the old one:
#   * HOME plays a one-shot "MMA" block-letter intro framed as a fight poster
#     headlining the latest numbered UFC card, then a vertical 4-item MENU:
#     Scrape / Database / Predict / Model.
#   * NAVIGATION is a SCREEN STACK with NO hotkey jumps: on a menu, Up/Down move
#     the selection and Enter pushes the chosen screen; Esc / Backspace pop one
#     level; the Home key clears back to the home menu; Ctrl+C quits. A persistent
#     FOOTER shows the contextual controls.
#   * DATABASE is a hub with two paths: "Browse events" and "Find a fighter".
#   * Scrape runs ASYNC on a background thread and streams into a loading overlay
#     (a braille spinner + a progress bar + the live log) while the event loop
#     keeps ticking — it never freezes.
#
# HOW IT STAYS HERMETIC / OFFLINE
#   * A tiny fixture SQLite DB is built in a tempdir with the sqlite3 CLI from
#     the canonical scraper-go/internal/store/schema.sql, seeded with known fighters
#     (Israel Adesanya, Robert Whittaker, Alex Pereira, Tom Aspinall), a few
#     fights on both sides of the 2023 train/test cutoff and one NUMBERED card
#     "UFC 281", exported as MMA_DB.
#   * A predictor is trained on that DB with `mma-cli train` and exported as
#     MMA_MODEL, so predictions come from the real in-process engine.
#   * The Go scraper is replaced by crates/mma-tui/tests/fixtures/stub_scraper.sh
#     (MMA_SCRAPER): it prints fixed progress lines (with a small sleep between
#     each so streaming is observable) and exits 0.
#
# USAGE
#   scripts/tui_smoke.sh            # build + run the smoke test
#   On success: prints "SMOKE OK" and exits 0.
#   On failure: prints "FAIL: ..." plus the captured screen, exits non-zero.
#
# REQUIREMENTS
#   tmux, the sqlite3 CLI, and cargo (e.g. via `nix develop`; override with
#   $CARGO).
#
# STEPS / ASSERTIONS
#   (1) Intro + Home menu  -> assert the "mma-tui" brand, the poster ("UFC 281",
#                             "MAIN CARD"), and the 4 menu options; assert the
#                             highlight "▶ " moves Scrape -> Database with Down.
#   (2) Database paths     -> Down/Enter into Database; "Browse events" opens the
#                             card (assert "UFC 281"); Esc back; "Find a fighter"
#                             narrows on "adesa" to "Israel Adesanya" and the
#                             profile shows a layman stat phrase.
#   (3) Predict full run   -> Home, Down x2, Enter into Predict; commit Israel
#                             Adesanya (Down, Enter); slot B offers only his
#                             eligible opponents (Tom Aspinall is filtered out);
#                             commit Robert Whittaker; assert the OUTPUT: a win
#                             %, the Win probability pane, both "If X wins"
#                             method cards and the tale of the tape.
#   (4) Scrape no-freeze   -> Home, Enter into Scrape; assert "Full: OFF"; press
#                             Ctrl+F -> "Full: ON"; Enter to run; assert the running
#                             overlay streams "saved event 1/3" AND the braille
#                             SPINNER glyph CHANGES across samples (loop not frozen)
#                             AND a completion line "Scraping finished OK".
#   (5) Quit               -> Home, Ctrl+C, assert the tmux session is gone.
# =============================================================================

set -euo pipefail

# --------------------------------------------------------------------------- #
# Constants / paths.
# --------------------------------------------------------------------------- #
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TUI_DIR="$REPO/crates/mma-tui"
CARGO="${CARGO:-cargo}"
BIN="$REPO/target/debug/mma-tui"
CLI="$REPO/target/debug/mma-cli"
SCHEMA="$REPO/scraper-go/internal/store/schema.sql"
FIX="$TUI_DIR/tests/fixtures"
STUB_SCRAPER="$FIX/stub_scraper.sh"

SES="mma_tui_smoke_$$"          # unique tmux session name (PID-tagged)
TMPDIR_SMOKE=""                 # filled in below; cleaned by trap
DB_PATH=""                      # fixture DB path; cleaned by trap
MODEL_PATH=""                   # trained fixture model; cleaned by trap

# --------------------------------------------------------------------------- #
# Cleanup: always kill the tmux session and remove the tempdir.
# --------------------------------------------------------------------------- #
cleanup() {
    tmux kill-session -t "$SES" 2>/dev/null || true
    [ -n "${TMPDIR_SMOKE:-}" ] && rm -rf "$TMPDIR_SMOKE" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

# --------------------------------------------------------------------------- #
# Helpers.
# --------------------------------------------------------------------------- #

# send KEYS... : forward key(s) to the TUI, then let the event loop redraw.
send() {
    tmux send-keys -t "$SES" "$@"
    sleep 0.4
}

# screen : dump the current pane as plain text (what the user sees).
screen() {
    tmux capture-pane -pt "$SES"
}

# fail MSG : print the message + the captured screen, then exit non-zero.
# (cleanup runs via the EXIT trap.)
fail() {
    echo "FAIL: $1"
    echo "----- captured screen -----"
    screen 2>/dev/null || echo "(no pane — session already gone)"
    echo "---------------------------"
    exit 1
}

# assert_contains TEXT : current screen must contain TEXT (fixed-string).
assert_contains() {
    screen | grep -qF "$1" || fail "missing '$1'"
}

# assert_not_contains TEXT : current screen must NOT contain TEXT (fixed-string).
assert_not_contains() {
    if screen | grep -qF "$1"; then
        fail "unexpectedly present: '$1'"
    fi
}

# overlay_spinner : extract the loading overlay's live braille SPINNER glyph from
# the rendered "Status" panel (the head reads e.g. "⠋ Scraping…  running  3s" while
# running). Prints the single spinner glyph, or nothing if none is on screen (the
# overlay isn't up, or the job finished and the spinner froze to a static "✓").
# Used to prove the event loop keeps ticking (no freeze): the glyph must advance.
overlay_spinner() {
    screen | awk '
        /Status/ { grab=1 }
        grab && /Output \(/ { exit }
        grab {
            # Print the first known braille spinner glyph on the line, if any.
            n = split("⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏", g, " ")
            for (i = 1; i <= n; i++) {
                if (index($0, g[i]) > 0) { print g[i]; exit }
            }
        }
    '
}

# wait_for TEXT : POLL the parsed screen for TEXT, up to ~6s, before asserting.
# Lets the first frame render and absorbs IPC / redraw latency.
wait_for() {
    local needle="$1"
    local i
    for i in $(seq 1 30); do
        if screen | grep -qF "$needle"; then
            return 0
        fi
        sleep 0.2
    done
    fail "timed out waiting for '$needle'"
}

# --------------------------------------------------------------------------- #
# 0. Preconditions.
# --------------------------------------------------------------------------- #
command -v tmux >/dev/null 2>&1 || { echo "FAIL: tmux not found on PATH"; exit 1; }
command -v "$CARGO" >/dev/null 2>&1 || { echo "FAIL: cargo not found ($CARGO)"; exit 1; }
command -v sqlite3 >/dev/null 2>&1 || { echo "FAIL: sqlite3 CLI not found on PATH"; exit 1; }
[ -x "$STUB_SCRAPER" ] || { echo "FAIL: stub scraper missing/not executable: $STUB_SCRAPER"; exit 1; }

# --------------------------------------------------------------------------- #
# 1. Build the binary.
# --------------------------------------------------------------------------- #
echo "[smoke] building mma-tui + mma-cli ..."
"$CARGO" build --manifest-path "$REPO/Cargo.toml" -p mma-tui -p mma-cli \
    || { echo "FAIL: cargo build failed"; exit 1; }
[ -x "$BIN" ] || { echo "FAIL: built binary not found at $BIN"; exit 1; }
[ -x "$CLI" ] || { echo "FAIL: built CLI not found at $CLI"; exit 1; }

# --------------------------------------------------------------------------- #
# 2. Build the hermetic fixture DB from the canonical schema, then train a
#    model on it.
#
#    Divisions the fights produce: Adesanya and Whittaker Middleweight, Aspinall
#    Heavyweight, Pereira both. So Adesanya's eligible opponents (at most one
#    division apart) are Pereira and Whittaker; Aspinall is two steps away.
# --------------------------------------------------------------------------- #
TMPDIR_SMOKE="$(mktemp -d "${TMPDIR:-/tmp}/mma_tui_smoke.XXXXXX")"
DB_PATH="$TMPDIR_SMOKE/fixture.db"
MODEL_PATH="$TMPDIR_SMOKE/predictor.json"
echo "[smoke] seeding fixture DB at $DB_PATH ..."
sqlite3 "$DB_PATH" < "$SCHEMA"
sqlite3 "$DB_PATH" <<'SQL'
-- Adesanya gets full career stats so his profile renders real numbers + layman
-- phrases (the str_acc explanation "...more precise punching and kicking" is asserted).
INSERT INTO fighters (name, height_in, weight_lbs, reach_in, stance, wins, losses, slpm, str_acc, sapm, str_def, td_avg, td_acc, td_def, sub_avg)
VALUES
    ('Israel Adesanya',  76, 185, 80, 'Switch',   24, 3, 3.93, 0.49, 3.06, 0.61, 0.07, 0.20, 0.71, 0.1),
    ('Robert Whittaker', 72, 185, 73, 'Orthodox', 25, 7, 4.46, 0.39, 3.30, 0.57, 0.55, 0.36, 0.69, 0.2),
    ('Alex Pereira',     76, 205, 79, 'Orthodox', 12, 2, 5.10, 0.59, 3.00, 0.50, 0.10, 0.40, 0.60, 0.1),
    ('Tom Aspinall',     77, 255, 78, 'Orthodox', 15, 3, 7.50, 0.65, 3.20, 0.55, 3.40, 0.60, 1.00, 0.9);

-- A NUMBERED card (so the home poster headlines "UFC 281") with its fight and
-- rounds, so the Browse-events path and the per-round panes are non-empty.
INSERT INTO events (title, date, location) VALUES ('UFC 281', '2022-11-12', 'New York, USA');
INSERT INTO fights (event_id, event_name, date, winner_name, loser_name, weight_class, method, round_ended, time_ended)
VALUES (1, 'UFC 281', '2022-11-12', 'Alex Pereira', 'Israel Adesanya', 'Middleweight', 'TKO', 5, 124);
INSERT INTO round_stats (fight_id, fighter_name, result, round_number)
VALUES (1, 'Alex Pereira', 'w', 5),
       (1, 'Israel Adesanya', 'l', 5);

-- Event-less history on both sides of the 2023 cutoff, so the model can train.
INSERT INTO fights (date, winner_name, loser_name, weight_class, method)
VALUES
    ('2020-03-07', 'Robert Whittaker', 'Israel Adesanya', 'Middleweight Bout', 'Decision - Split'),
    ('2021-06-12', 'Alex Pereira', 'Tom Aspinall', 'Heavyweight Bout', 'KO/TKO'),
    ('2022-02-12', 'Israel Adesanya', 'Robert Whittaker', 'UFC Middleweight Title Bout', 'Decision - Unanimous'),
    ('2022-07-02', 'Tom Aspinall', 'Alex Pereira', 'Heavyweight Bout', 'Submission'),
    ('2023-03-04', 'Israel Adesanya', 'Robert Whittaker', 'Middleweight Bout', 'Decision - Unanimous');
SQL
[ -f "$DB_PATH" ] || { echo "FAIL: could not create fixture DB"; exit 1; }

echo "[smoke] training the fixture model ..."
"$CLI" --db "$DB_PATH" --model "$MODEL_PATH" train >/dev/null 2>&1 \
    || { echo "FAIL: mma-cli train failed on the fixture DB"; exit 1; }

# --------------------------------------------------------------------------- #
# 3. Launch the TUI in a DETACHED tmux session, fixed 140x45 window.
#    Env overrides make it fully hermetic. We launch the prebuilt binary via a
#    login shell so the user profile (PATH etc.) is available.
# --------------------------------------------------------------------------- #
echo "[smoke] launching TUI in detached tmux session '$SES' ..."

# Make sure any stale session with this name is gone first.
tmux kill-session -t "$SES" 2>/dev/null || true

tmux new-session -d -s "$SES" -x 140 -y 45 \
    "TERM=xterm-256color MMA_DB='$DB_PATH' MMA_MODEL='$MODEL_PATH' MMA_SCRAPER='$STUB_SCRAPER' '$BIN'"

# Give the alt-screen event loop a moment to draw the first frame.
sleep 1.0

# --------------------------------------------------------------------------- #
# STEP 1: Intro + Home menu render; the selection highlight moves with Down.
# --------------------------------------------------------------------------- #
echo "[smoke] step 1: intro + home menu render"
wait_for "mma-tui"
assert_contains "mma-tui"
# The fight poster headlines the latest numbered card + the 4-option menu.
wait_for "MAIN CARD"
assert_contains "MAIN CARD"
wait_for "UFC 281"
assert_contains "UFC 281"
for opt in Scrape Database Predict Model; do
    assert_contains "$opt"
done
# The home footer is unique to the root menu (no Esc Back).
assert_contains "⏎ select · ^C quit"
# Highlight starts on Scrape, then moves to Database with Down.
wait_for "▶ Scrape"
assert_contains "▶ Scrape"
send Down
wait_for "▶ Database"
assert_contains "▶ Database"
assert_not_contains "▶ Scrape"
# Back up to Scrape so we leave the menu where we found it.
send Up
wait_for "▶ Scrape"

# --------------------------------------------------------------------------- #
# STEP 2: Database hub — BOTH paths.
#
#   2a. Browse events: Down/Enter into Database, Enter on "Browse events", Enter
#       to open the seeded card, assert the fight row renders.
#   2b. Find a fighter: Esc back to the hub, Down/Enter into "Find a fighter",
#       type "adesa" to narrow to Adesanya, Enter to open his profile, assert a
#       layman stat phrase.
# --------------------------------------------------------------------------- #
echo "[smoke] step 2a: database -> browse events"
send Down            # select Database
send Enter           # push Database hub
wait_for "Choose a path"
assert_contains "Browse events"
assert_contains "Find a fighter"
send Enter           # "Browse events" is the first option (already selected)
wait_for "Home › Database › Events"
assert_contains "UFC 281"
send Enter           # open the highlighted event's card
wait_for "Home › Database › Events › Fight card"
wait_for "Alex Pereira def. Israel Adesanya"
assert_contains "Alex Pereira def. Israel Adesanya"

echo "[smoke] step 2b: database -> find a fighter -> profile"
send Escape          # card -> Events
wait_for "Home › Database › Events"
send Escape          # Events -> Database hub
wait_for "Choose a path"
send Down            # select "Find a fighter"
send Enter           # push the fuzzy search
wait_for "Search"
# Type the query a character at a time (mirrors live narrowing).
send "a"; send "d"; send "e"; send "s"; send "a"
wait_for "Fighters (1)"
assert_contains "Israel Adesanya"
send Enter           # open the profile
wait_for "Career stats"
assert_contains "Striking accuracy"
# Layman phrase straight from stats_text::explain(str_acc).
assert_contains "more precise punching"
assert_contains "Record:"

# --------------------------------------------------------------------------- #
# STEP 3: Predict: Home, then drive a FULL prediction and assert the OUTPUT.
#
# The exact numbers are covered by the Rust e2e suite (which computes them from
# the same model); here we prove the whole surface renders:
#   * Home, Down x2 selects Predict; Enter pushes it (focus slot A over the
#     sorted roster: Alex Pereira, Israel Adesanya, Robert Whittaker, Tom
#     Aspinall).
#   * Down once + Enter commits A = Israel Adesanya and moves focus to slot B.
#   * Slot B offers only his eligible opponents (Pereira, Whittaker); Tom
#     Aspinall (Heavyweight, two divisions away) is filtered out.
#   * Typing "whit" + Enter commits B = Robert Whittaker and the prediction runs.
# --------------------------------------------------------------------------- #
echo "[smoke] step 3: predict runs and renders a probability + tale"
tmux send-keys -t "$SES" Home    # clear the stack back to the home menu
sleep 0.4
wait_for "⏎ select · ^C quit"
send Down            # Scrape -> Database
send Down            # Database -> Predict
send Enter           # push Predict
wait_for "Fighter A"
assert_contains "Fighter B"
wait_for "Matches (4)"

send Down
send Enter
wait_for "✓ Israel Adesanya"
wait_for "Matches (2)"
assert_not_contains "Tom Aspinall"

send "w"; send "h"; send "i"; send "t"
wait_for "Matches (1)"
send Enter
wait_for "✓ Robert Whittaker"

wait_for "Win probability"
assert_contains "%"
assert_contains "If Israel Adesanya wins ·"
assert_contains "If Robert Whittaker wins ·"
assert_contains "Best path:"
wait_for "Tale of the tape"
assert_contains "Elo rating"
assert_contains "Middleweight"
# An eligible matchup never shows refusal vocabulary.
assert_not_contains "refused"
assert_not_contains "ineligible"
assert_not_contains "not allowed"
assert_not_contains "cross-"

# --------------------------------------------------------------------------- #
# STEP 4: Scrape — chips + NO-FREEZE streaming + completion.
#
# Home, Enter into Scrape; assert the "Full: OFF" chip and that Ctrl+F flips it ON;
# Enter runs the (stub) scraper. WHILE it runs we prove the loop is NOT frozen:
# a mid-run progress line streams in AND the braille SPINNER glyph CHANGES across
# repeated samples. Finally the app's own completion marker appears.
# --------------------------------------------------------------------------- #
echo "[smoke] step 4: scrape streams without freezing"
tmux send-keys -t "$SES" Home
sleep 0.4
wait_for "⏎ select · ^C quit"
send Enter           # Scrape is the first option (already highlighted)
wait_for "Scraper options"
assert_contains "Full: OFF"
send C-f
wait_for "Full: ON"
assert_contains "Full: ON"
send C-f             # flip back OFF (cheap incremental run)
wait_for "Full: OFF"
send Enter           # RUN the async job + loading overlay

# Running state: the overlay footer shows the running hint, and an early progress
# line streams in BEFORE completion (proof of progressive, non-blocking output).
wait_for "running"
assert_contains "running"
wait_for "saved event 1/3"
assert_contains "saved event 1/3"

# NO-FREEZE PROOF: the braille spinner advances while the job runs. The overlay's
# only motion is the spinner, which the still-ticking event loop re-renders every
# frame. We SAMPLE the live glyph repeatedly across a window and require it to take
# on MORE THAN ONE distinct value — a frozen loop can only ever render a single
# glyph, so >1 distinct glyph is exactly the liveness signal (and sampling many
# times, rather than diffing two fixed captures, is immune to braille-cycle
# aliasing + scheduling jitter).
SAW_SPINNER=""
DISTINCT_SPINNERS=""
for _ in $(seq 1 15); do
    g="$(overlay_spinner)"
    if [ -n "$g" ]; then
        SAW_SPINNER="yes"
        case " $DISTINCT_SPINNERS " in
            *" $g "*) : ;;
            *) DISTINCT_SPINNERS="$DISTINCT_SPINNERS $g" ;;
        esac
    fi
    # Stop early once we've observed two distinct glyphs.
    set -- $DISTINCT_SPINNERS
    [ "$#" -ge 2 ] && break
    sleep 0.1
done
[ -n "$SAW_SPINNER" ] || fail "loading overlay had no braille spinner glyph while running"
set -- $DISTINCT_SPINNERS
if [ "$#" -lt 2 ]; then
    fail "braille spinner did not advance while running (event loop frozen?); saw:$DISTINCT_SPINNERS"
fi

# Completion: the app appends "$ Scraping finished OK" after the job exits OK.
wait_for "Scraping finished OK"
assert_contains "Scraping finished OK"
# The finished overlay is dismissable; Enter returns to the Scrape options.
send Enter
wait_for "Scraper options"

# --------------------------------------------------------------------------- #
# STEP 5: Quit — Home, then Ctrl+C; the tmux session/pane must disappear.
# --------------------------------------------------------------------------- #
echo "[smoke] step 5: quit ends the session"
tmux send-keys -t "$SES" Home
sleep 0.4
wait_for "⏎ select · ^C quit"
tmux send-keys -t "$SES" C-c

# Poll for the session to vanish (the binary exits, tmux reaps the pane).
gone=0
for _ in $(seq 1 30); do
    if ! tmux has-session -t "$SES" 2>/dev/null; then
        gone=1
        break
    fi
    sleep 0.2
done
[ "$gone" -eq 1 ] || fail "TUI did not quit (tmux session '$SES' still alive)"

echo "SMOKE OK"
exit 0
