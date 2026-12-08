//! "Playwright for the TUI" — true END-TO-END tests for `mma-tui` (REDESIGN).
//!
//! Each test spawns the REAL compiled `mma-tui` binary inside a pseudo-terminal
//! (`portable-pty`), feeds raw keystrokes to the PTY master, and parses the
//! emitted ANSI byte stream into a screen grid (`vt100`) that we scrape for
//! visible text. There is no access to internal app state — we only assert on
//! what a human would actually see rendered, then drive the quit binding and
//! confirm the process exits cleanly.
//!
//! These tests target the REDESIGNED UX (see the locked spec), NOT the old one:
//!   * HOME plays a one-shot "MMA" block-letter intro framed as a fight poster
//!     that headlines the latest numbered UFC card, then shows a vertical 4-item
//!     MENU: Scrape / Database / Predict / Model.
//!   * NAVIGATION is a SCREEN STACK with NO hotkey jumps. On a menu, ↑/↓ move the
//!     selection and ⏎ pushes the chosen screen; Esc AND Backspace pop one level;
//!     the Home key clears back to the home menu; Ctrl+C quits. A persistent FOOTER
//!     shows the contextual controls (e.g. "↑↓ move · ⏎ select · …").
//!   * DATABASE is a hub with two working paths: "Browse events" (events → a card
//!     → a fighter) and "Find a fighter" (live fuzzy search → a fighter profile).
//!   * Long actions (scrape) run on a BACKGROUND thread and stream into a loading
//!     overlay (a braille spinner + a progress bar + the live log) while the event
//!     loop KEEPS TICKING (never freezes).
//!
//! HERMETIC: every (non-ignored) test runs the binary against a fixture built
//! here, wired in through env overrides resolved in `src/config.rs`, so there is
//! NO network and NO real data:
//!   * `MMA_DB`      -> a tiny SQLite database seeded through `mma-data`'s
//!     schema-faithful fixtures.
//!   * `MMA_MODEL`   -> a predictor trained on that database with `mma-ml`
//!     (or a missing file, to exercise the untrained path and the Train action).
//!   * `MMA_SCRAPER` -> `tests/fixtures/stub_scraper.sh` (canned progress lines,
//!     with a small sleep between each so streaming + the non-blocking loop are
//!     OBSERVABLE mid-run).
//!
//! Expected probabilities come from loading the same model through `mma-ml`, so
//! each test proves the TUI renders the predictor's answer faithfully.
//!
//! Timing: the TUI redraws on a 100ms tick and the model load, training and the
//! scraper run asynchronously, so EVERY assertion is preceded by a poll that
//! waits (up to a few seconds) for the expected text to appear. Nothing here
//! sleeps-then-asserts blindly (the ONE deliberate exception is the no-freeze
//! test, which compares two timed captures to prove the animation is advancing).
//!
//! Run just these: `cargo test --test e2e`
//! The single ignored real-stack smoke test: `cargo test --test e2e -- --ignored`

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mma_data::fixtures::{FixtureDb, NewFight, NewFighter};
use mma_ml::artifact::train_and_save;
use mma_ml::method::{MethodProbabilities, MethodSplit};
use mma_ml::prediction::{Prediction, SnapshotSelector, Verdict};
use mma_ml::predictor::Predictor;
use mma_ml::training::TrainingConfig;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};

// =========================================================================== //
// KEY ENCODINGS (xterm) — sent as raw bytes to the PTY master.
// =========================================================================== //

const ENTER: &str = "\r";
const ESC: &str = "\x1b";
const UP: &str = "\x1b[A";
const DOWN: &str = "\x1b[B";
#[allow(dead_code)]
const LEFT: &str = "\x1b[D";
const RIGHT: &str = "\x1b[C";
/// xterm "Home" key. crossterm decodes both `\x1b[H` and `\x1b[1~` as
/// `KeyCode::Home`; we use the CSI-H form that the binary's nav stack treats as
/// "clear back to the home menu".
const HOME: &str = "\x1b[H";
#[allow(dead_code)]
const TAB: &str = "\t";
const CTRL_C: &str = "\x03";
const CTRL_R: &str = "\x12";
const CTRL_P: &str = "\x10";
const CTRL_S: &str = "\x13";
const CTRL_U: &str = "\x15";
const CTRL_F: &str = "\x06";
const CTRL_T: &str = "\x14";
const CTRL_L: &str = "\x0c";
const CTRL_BACKSPACE: &str = "\x08";
const BACKSPACE: &str = "\x7f";

/// Fixed PTY geometry for every session (rows x cols).
const ROWS: u16 = 45;
const COLS: u16 = 140;

/// How long to wait for expected text to render before giving up.
const POLL_TIMEOUT: Duration = Duration::from_secs(5);
/// How long to wait for the child to exit after a quit key.
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

// =========================================================================== //
// BUILD: compile the binary once, before any test runs it.
// =========================================================================== //

/// Path to the `mma-tui` binary. Cargo builds it for integration tests and
/// exposes its location, so tests run the compiled binary in a PTY (not via
/// `cargo run`, whose progress output would pollute the terminal).
fn mma_tui_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_mma-tui"))
}

/// Absolute path to this crate's root (`crates/mma-tui/`).
fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Absolute path to the committed E2E fixtures directory.
fn fixtures_dir() -> PathBuf {
    crate_dir().join("tests").join("fixtures")
}

/// Absolute path to the repo root (two levels above this crate).
fn repo_root() -> PathBuf {
    crate_dir()
        .ancestors()
        .nth(2)
        .expect("the crate lives at <repo>/crates/mma-tui")
        .to_path_buf()
}

// =========================================================================== //
// FIXTURE: a tiny real database plus a model trained on it.
// =========================================================================== //

/// The predictor's roster (fighters with at least one decisive fight), sorted,
/// with the weight classes their fights put them in:
///   * Alex Pereira: Middleweight + Heavyweight
///   * Israel Adesanya: Middleweight
///   * Joaquin Buckley: Welterweight
///   * Robert Whittaker: Welterweight + Middleweight
///   * Tom Aspinall: Heavyweight
///
/// Under the default policy (at most one division apart) Adesanya's eligible
/// opponents are Pereira, Buckley and Whittaker; Aspinall is two steps away.
/// Jon Jones and Conor McGregor are in the database without fights, so they are
/// searchable on the Database screens but are not on the roster.
const ROSTER: [&str; 5] = [
    "Alex Pereira",
    "Israel Adesanya",
    "Joaquin Buckley",
    "Robert Whittaker",
    "Tom Aspinall",
];
const ADESANYA: &str = "Israel Adesanya";
const WHITTAKER: &str = "Robert Whittaker";

/// A seeded temporary database and the path the TUI should load its model
/// from. Dropping it removes both.
struct Fixture {
    db: FixtureDb,
    model: PathBuf,
    _model_dir: tempfile::TempDir,
}

impl Fixture {
    /// The seeded database with no model trained yet.
    fn untrained() -> Fixture {
        let db = FixtureDb::new();
        seed(&db);
        let model_dir = tempfile::tempdir().expect("model temp dir");
        Fixture {
            model: model_dir.path().join("predictor.json"),
            db,
            _model_dir: model_dir,
        }
    }

    /// The seeded database with a model trained on it, exactly as the Model
    /// screen's train action would produce.
    fn trained() -> Fixture {
        let fixture = Fixture::untrained();
        train_and_save(
            fixture.db.path(),
            &fixture.model,
            &TrainingConfig::default(),
            |_| {},
        )
        .expect("train the fixture model");
        fixture
    }

    /// Adds a far-future event with two scheduled bouts: an allowed matchup
    /// (Adesanya vs Whittaker) and one the weight-class gate refuses
    /// (Aspinall, a heavyweight, vs Whittaker).
    fn with_upcoming_card(self) -> Fixture {
        self.db.execute(
            "INSERT INTO events (title, date, location) \
             VALUES ('UFC Future Night', '2099-01-10', 'Test City')",
        );
        let event = self
            .db
            .open()
            .events()
            .expect("events")
            .into_iter()
            .find(|e| e.title == "UFC Future Night")
            .expect("future event")
            .event_id;
        for (a, b, class) in [
            (ADESANYA, WHITTAKER, "Middleweight Bout"),
            ("Tom Aspinall", WHITTAKER, "Light Heavyweight Bout"),
        ] {
            self.db.add_fight(&NewFight {
                method: None,
                ..NewFight::new("2099-01-10", a, b)
                    .event(event, "UFC Future Night")
                    .weight_class(class)
            });
        }
        self
    }

    /// Env overrides pointing the TUI at this fixture and the stub scraper.
    fn env(&self) -> Vec<(String, String)> {
        vec![
            ("MMA_DB".to_string(), self.db.path().display().to_string()),
            ("MMA_MODEL".to_string(), self.model.display().to_string()),
            (
                "MMA_SCRAPER".to_string(),
                fixtures_dir().join("stub_scraper.sh").display().to_string(),
            ),
        ]
    }

    /// The prediction the TUI should render for `a` vs `b` (current
    /// snapshots), computed through the same library the TUI calls.
    fn expected(&self, a: &str, b: &str) -> Expected {
        let predictor = Predictor::load(&self.model, self.db.path()).expect("load fixture model");
        let prediction = predictor
            .predict(a, SnapshotSelector::Current, b, SnapshotSelector::Current)
            .expect("fixture matchup is predictable");
        Expected::from(prediction)
    }
}

/// The strings an allowed prediction renders as.
struct Expected {
    prediction: Prediction,
    pct_a: String,
    pct_b: String,
    methods: MethodSplit,
}

impl From<Prediction> for Expected {
    fn from(prediction: Prediction) -> Expected {
        let Verdict::Allowed {
            prob_a,
            prob_b,
            methods,
            ..
        } = prediction.verdict.clone()
        else {
            panic!("fixture matchup should be allowed: {prediction:?}");
        };
        Expected {
            pct_a: pct(prob_a),
            pct_b: pct(prob_b),
            methods,
            prediction,
        }
    }
}

impl Expected {
    /// Each fighter's "If X wins · P%" card title.
    fn card_titles(&self) -> [String; 2] {
        [
            format!("If {} wins · {}", self.prediction.a.name, self.pct_a),
            format!("If {} wins · {}", self.prediction.b.name, self.pct_b),
        ]
    }

    /// Each fighter's "Best path: <method> · P% overall" callout.
    fn best_paths(&self) -> [String; 2] {
        let m = &self.methods;
        [
            best_path(&m.a_given_win, &m.a),
            best_path(&m.b_given_win, &m.b),
        ]
    }
}

/// The most likely way to win given a win, and its share of all outcomes.
fn best_path(given: &MethodProbabilities, joint: &MethodProbabilities) -> String {
    let rows = [
        ("decision", given.decision, joint.decision),
        ("KO/TKO", given.ko_tko, joint.ko_tko),
        ("submission", given.submission, joint.submission),
    ];
    let (label, _, overall) = rows
        .into_iter()
        .max_by(|x, y| x.1.total_cmp(&y.1))
        .expect("three methods");
    format!("Best path: {label} · {} overall", pct(overall))
}

/// A probability as the TUI renders it.
fn pct(p: f64) -> String {
    format!("{:.0}%", p * 100.0)
}

/// Seeds the fighters and fights described on [`ROSTER`]. One NUMBERED event
/// (UFC 287) headlines the home poster and gives the Browse-events path a card;
/// the other fights have no event, so the events list stays at one entry.
fn seed(db: &FixtureDb) {
    let fighter = |name: &str, record: (i64, i64), career: [Option<f64>; 8]| NewFighter {
        wins: record.0,
        losses: record.1,
        career,
        stance: Some("Orthodox".into()),
        height_in: Some(74),
        reach_in: Some(76),
        ..NewFighter::named(name)
    };
    db.add_fighter(&fighter(
        ADESANYA,
        (24, 3),
        [3.93, 0.49, 3.06, 0.61, 0.07, 0.20, 0.71, 0.1].map(Some),
    ));
    db.add_fighter(&fighter(
        WHITTAKER,
        (25, 7),
        [4.46, 0.39, 3.30, 0.57, 0.55, 0.36, 0.69, 0.2].map(Some),
    ));
    let mut pereira = [None; 8];
    pereira[0] = Some(5.10);
    pereira[1] = Some(0.59);
    db.add_fighter(&fighter("Alex Pereira", (9, 2), pereira));
    for name in [
        "Joaquin Buckley",
        "Tom Aspinall",
        "Jon Jones",
        "Conor McGregor",
    ] {
        db.add_fighter(&NewFighter::named(name));
    }

    for (date, winner, loser, class, method) in [
        (
            "2020-03-07",
            WHITTAKER,
            ADESANYA,
            "Middleweight Bout",
            "Decision - Split",
        ),
        (
            "2021-06-12",
            "Alex Pereira",
            "Tom Aspinall",
            "Heavyweight Bout",
            "KO/TKO",
        ),
        (
            "2021-10-16",
            WHITTAKER,
            "Joaquin Buckley",
            "Welterweight Bout",
            "Decision - Unanimous",
        ),
        (
            "2022-02-12",
            ADESANYA,
            WHITTAKER,
            "UFC Middleweight Title Bout",
            "Decision - Unanimous",
        ),
        (
            "2022-07-02",
            "Tom Aspinall",
            "Alex Pereira",
            "Heavyweight Bout",
            "Submission",
        ),
    ] {
        db.add_fight(
            &NewFight::new(date, winner, loser)
                .weight_class(class)
                .method(method),
        );
    }
    let ufc_287 = db.add_event("UFC 287", Some("2023-04-08"));
    db.add_fight(
        &NewFight::new("2023-04-08", ADESANYA, "Alex Pereira")
            .event(ufc_287, "UFC 287")
            .weight_class("Middleweight")
            .method("KO/TKO"),
    );
}

// =========================================================================== //
// PTY SESSION: spawn the binary in a pty, stream output into a vt100 parser.
// =========================================================================== //

/// A live `mma-tui` session driven through a pseudo-terminal.
///
/// Owns the PTY master, the child handle, and a background reader thread that
/// continuously feeds the child's output bytes into a `vt100::Parser` behind a
/// mutex. Keystrokes are written to the master; the rendered screen is scraped
/// from the parser. Dropping the session tears the child down.
struct Session {
    /// Writer half of the PTY master (keystrokes go here).
    writer: Box<dyn Write + Send>,
    /// The child process handle (so we can wait / kill it).
    child: Box<dyn portable_pty::Child + Send + Sync>,
    /// Shared terminal-emulator state fed by the reader thread.
    parser: Arc<Mutex<vt100::Parser>>,
    /// Set once the reader thread observes EOF (child closed the PTY).
    eof: Arc<Mutex<bool>>,
    /// Keep the master pair alive for the session's lifetime.
    _master: Box<dyn portable_pty::MasterPty + Send>,
    /// Fixture (database + model) whose lifetime must outlast the child.
    fixture: Fixture,
}

impl Session {
    /// Spawn the TUI against `fixture` at the default 45x140 geometry.
    fn spawn(fixture: Fixture) -> Session {
        let env = fixture.env();
        Session::spawn_with(fixture, env)
    }

    /// Spawn the TUI against the seeded database with a trained model.
    fn spawn_trained() -> Session {
        Session::spawn(Fixture::trained())
    }

    /// Spawn the TUI against `fixture` in a smaller `rows` x `cols` terminal.
    fn spawn_sized_fixture(fixture: Fixture, rows: u16, cols: u16) -> Session {
        let env = fixture.env();
        Session::spawn_sized(fixture, env, rows, cols)
    }

    /// Spawn the binary in a PTY with `env` applied on top of a clean base.
    ///
    /// `TERM=xterm-256color` and a fixed 45x140 size are always set so rendering
    /// is deterministic regardless of the (TTY-less) test runner environment.
    fn spawn_with(fixture: Fixture, env: Vec<(String, String)>) -> Session {
        Session::spawn_sized(fixture, env, ROWS, COLS)
    }

    /// [`Session::spawn_with`] at an explicit `rows` x `cols` geometry.
    fn spawn_sized(fixture: Fixture, env: Vec<(String, String)>, rows: u16, cols: u16) -> Session {
        let bin = mma_tui_bin();

        let pty = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("openpty");

        let mut cmd = CommandBuilder::new(bin);
        cmd.cwd(repo_root());
        cmd.env("TERM", "xterm-256color");
        // Stable terminal behavior; avoid any locale-dependent rendering.
        cmd.env("LC_ALL", "C.UTF-8");
        for (k, v) in &env {
            cmd.env(k, v);
        }

        let child = pty.slave.spawn_command(cmd).expect("spawn mma-tui in pty");
        // Drop the slave so that when the child exits, the master read sees EOF.
        drop(pty.slave);

        let mut reader = pty.master.try_clone_reader().expect("clone pty reader");
        let writer = pty.master.take_writer().expect("take pty writer");

        let parser = Arc::new(Mutex::new(vt100::Parser::new(rows, cols, 0)));
        let eof = Arc::new(Mutex::new(false));

        // Reader thread: pump child output into the vt100 parser until EOF.
        {
            let parser = Arc::clone(&parser);
            let eof = Arc::clone(&eof);
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break, // EOF: child closed the PTY.
                        Ok(n) => {
                            if let Ok(mut p) = parser.lock() {
                                p.process(&buf[..n]);
                            }
                        }
                        Err(_) => break,
                    }
                }
                if let Ok(mut e) = eof.lock() {
                    *e = true;
                }
            });
        }

        Session {
            writer,
            child,
            parser,
            eof,
            _master: pty.master,
            fixture,
        }
    }

    /// Current rendered screen as plain text (rows joined by '\n', trailing
    /// blank cells trimmed). This is what a human sees right now.
    fn screen(&self) -> String {
        let p = self.parser.lock().expect("parser lock");
        p.screen().contents()
    }

    /// Send raw bytes (keystrokes / escape sequences) to the PTY master.
    fn send(&mut self, s: &str) {
        self.writer
            .write_all(s.as_bytes())
            .expect("write to pty master");
        self.writer.flush().expect("flush pty master");
    }

    /// Block until the rendered screen CONTAINS `needle`, or panic on timeout.
    ///
    /// Returns the matching screen snapshot so callers can make further
    /// assertions on the same frame without re-reading.
    fn wait_for(&self, needle: &str) -> String {
        self.wait_for_with_timeout(needle, POLL_TIMEOUT)
    }

    /// Block until the rendered screen does NOT contain `needle`.
    fn wait_until_absent(&self, needle: &str) -> String {
        let start = Instant::now();
        loop {
            let screen = self.screen();
            if !screen.contains(needle) {
                return screen;
            }
            if start.elapsed() >= POLL_TIMEOUT {
                panic!(
                    "timed out after {:?} waiting for {needle:?} to disappear.\n--- last screen ---\n{screen}\n--- end ---",
                    POLL_TIMEOUT
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn wait_for_with_timeout(&self, needle: &str, timeout: Duration) -> String {
        let start = Instant::now();
        loop {
            let screen = self.screen();
            if screen.contains(needle) {
                return screen;
            }
            if start.elapsed() >= timeout {
                panic!(
                    "timed out after {:?} waiting for {needle:?}.\n--- last screen ---\n{screen}\n--- end ---",
                    timeout
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// True once the reader thread has observed the child closing the PTY.
    fn saw_eof(&self) -> bool {
        *self.eof.lock().expect("eof lock")
    }

    /// Wait for the child to exit and return whether it exited successfully,
    /// panicking on timeout. Also waits for the PTY to reach EOF.
    fn wait_clean_exit(&mut self) -> bool {
        let start = Instant::now();
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    // Drain the rest of the output stream too.
                    while !self.saw_eof() && start.elapsed() < EXIT_TIMEOUT {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    return status.success();
                }
                Ok(None) => {
                    if start.elapsed() >= EXIT_TIMEOUT {
                        panic!("child did not exit within {EXIT_TIMEOUT:?}");
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => panic!("error waiting for child: {e}"),
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Best-effort teardown so a failed assertion never leaves a stray child.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// =========================================================================== //
// SHARED NAV HELPERS (the redesign's screen-stack flows).
// =========================================================================== //

/// Wait for the home menu to be ready: the brand, the poster banner and all four
/// top-level menu options. Returns the matching screen. Used at the start of
/// every test to absorb the one-shot intro + model-load latency before driving
/// keys, and as the canonical "we're back home" check after Esc/Home.
fn wait_home(s: &Session) -> String {
    s.wait_for("mma-tui");
    s.wait_for("Scrape");
    s.wait_for("Predict");
    // The home footer is unique to the root menu (no "Esc Back" — you can't go
    // back from home), so it doubles as a "current screen == Home" assertion.
    s.wait_for("↑↓ move · ⏎ select · ^C quit")
}

/// Quit via Ctrl+C only.
fn send_quit(s: &mut Session) {
    s.send(CTRL_C);
}

/// The nav breadcrumb (the header's body line, e.g. "Home › Database › Find a
/// fighter") with the box-drawing frame chars stripped. Lets navigation tests
/// assert on the ACTUAL current stack rather than guessing from body text.
///
/// The breadcrumb row is the FIRST line containing the "›" separator; the bare
/// root ("Home" with no children) has no separator, so we fall back to the first
/// framed line whose stripped content is exactly "Home".
fn breadcrumb(screen: &str) -> String {
    // Strip the vertical box border + surrounding whitespace from a framed row.
    let strip = |l: &str| -> String {
        l.chars()
            .filter(|c| !matches!(c, '│' | '┌' | '┐' | '└' | '┘' | '─'))
            .collect::<String>()
            .trim()
            .to_string()
    };
    // Deepened stacks: the breadcrumb is the line carrying the "›" separator.
    if let Some(line) = screen.lines().find(|l| l.contains('›')) {
        return strip(line);
    }
    // Root: find the framed line that strips to exactly "Home".
    screen
        .lines()
        .map(strip)
        .find(|s| s == "Home")
        .unwrap_or_default()
}

/// Move the home-menu selection DOWN `n` times (each keypress + a redraw beat),
/// then ⏎ to push the chosen screen.
fn home_select_and_enter(s: &mut Session, down: usize) {
    for _ in 0..down {
        s.send(DOWN);
        std::thread::sleep(Duration::from_millis(120));
    }
    s.send(ENTER);
}

/// Extract only the left-hand column of a rendered screen — the fighter search
/// box + results list live there (left ~38-50% of the width), while the profile
/// and fight-history panes are on the right. Lets list-membership assertions
/// ignore names that legitimately appear in the right-hand panes.
fn results_list_region(screen: &str) -> String {
    const SPLIT: usize = 52;
    screen
        .lines()
        .map(|line| {
            let chars: Vec<char> = line.chars().collect();
            let end = chars.len().min(SPLIT);
            chars[..end].iter().collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// =========================================================================== //
// TESTS
// =========================================================================== //

/// 1. INTRO + HOME: launch shows the block-letter "MMA" banner inside a fight
///    poster that headlines the latest NUMBERED UFC card from the seeded DB
///    ("UFC 287"), and the vertical 4-option menu (Scrape / Database / Predict /
///    Model) is visible. The selection HIGHLIGHT moves with ↑/↓: the highlight
///    glyph "▶ " starts on Scrape and lands on Database after one Down. Then
///    Ctrl+C quits cleanly.
#[test]
fn intro_and_home_menu() {
    let mut s = Session::spawn_trained();

    // Brand + all four menu options + the home-only footer.
    let screen = wait_home(&s);
    for opt in ["Scrape", "Database", "Predict", "Model"] {
        assert!(
            screen.contains(opt),
            "home menu should list the {opt} option:\n{screen}"
        );
    }

    // The fight-poster: the one-shot "MMA" block letters reveal into a poster
    // card, and the poster headlines the latest numbered card. The headline +
    // menu are drawn every frame, so they appear regardless of intro progress.
    let poster = s.wait_for("TONIGHT");
    assert!(
        poster.contains("MAIN CARD"),
        "the poster should carry the fight-card banner:\n{poster}"
    );
    let card = s.wait_for("UFC 287");
    assert!(
        card.contains("UFC 287"),
        "the poster should headline the latest numbered card (UFC 287):\n{card}"
    );
    // The chunky block-letter logo uses the full-block glyph; once the intro has
    // revealed at least one column it must be on screen.
    let logo = s.wait_for("█");
    assert!(
        logo.contains('█'),
        "the block-letter MMA logo should render:\n{logo}"
    );

    // Selection highlight starts on the first option (Scrape).
    let home = s.wait_for("▶ Scrape");
    assert!(
        home.contains("▶ Scrape"),
        "the initial highlight should be on Scrape:\n{home}"
    );

    // ↓ moves the highlight to Database (and OFF Scrape).
    s.send(DOWN);
    let moved = s.wait_for("▶ Database");
    assert!(
        !moved.contains("▶ Scrape"),
        "the highlight must move OFF Scrape after Down:\n{moved}"
    );

    // ↑ moves it back up to Scrape.
    s.send(UP);
    s.wait_for("▶ Scrape");

    // Quit on Home with Ctrl+C -> clean exit.
    send_quit(&mut s);
    assert!(
        s.wait_clean_exit(),
        "process should exit successfully on Ctrl+C"
    );
}

/// 2. NAVIGATION (screen stack, no hotkey jumps): ⏎ on a menu PUSHES into a
///    screen; Esc AND Backspace each POP one level; the Home key clears the whole
///    stack back to the home menu. Each transition is asserted via the rendered
///    breadcrumb so we prove the screen ACTUALLY changes. Finally q quits.
#[test]
fn navigation_push_pop_home() {
    let mut s = Session::spawn_trained();
    wait_home(&s);

    // PUSH: Down to Database, Enter -> Database hub. Breadcrumb deepens.
    home_select_and_enter(&mut s, 1);
    let db = s.wait_for("Choose a path");
    assert_eq!(
        breadcrumb(&db),
        "Home › Database",
        "Enter should push the Database screen:\n{db}"
    );
    // The Database screen exposes the contextual footer WITH a Back hint (proving
    // we're no longer on the un-poppable Home).
    assert!(
        db.contains("Esc Back"),
        "non-home screens must show an Esc Back hint:\n{db}"
    );

    // PUSH deeper: Down to "Find a fighter", Enter -> FighterSearch.
    s.send(DOWN);
    std::thread::sleep(Duration::from_millis(120));
    s.send(ENTER);
    let search = s.wait_for("Home › Database › Find a fighter");
    assert!(
        search.contains("Search"),
        "should have pushed the fighter-search screen:\n{search}"
    );

    // POP with Esc: back up one level to the Database hub.
    s.send(ESC);
    let back1 = s.wait_for("Choose a path");
    assert_eq!(
        breadcrumb(&back1),
        "Home › Database",
        "Esc should pop one level back to Database:\n{back1}"
    );

    // PUSH again, then POP with BACKSPACE (the other back binding): from the
    // Browse-events list back to the Database hub.
    s.send(UP); // select "Browse events"
    std::thread::sleep(Duration::from_millis(120));
    s.send(ENTER);
    let events = s.wait_for("Home › Database › Events");
    assert!(
        events.contains("Events ("),
        "Enter should push the Events list:\n{events}"
    );
    s.send(BACKSPACE);
    let back2 = s.wait_for("Choose a path");
    assert_eq!(
        breadcrumb(&back2),
        "Home › Database",
        "Backspace should pop one level back to Database:\n{back2}"
    );

    // HOME key: from anywhere, clear the whole stack back to the home menu.
    // Go one level deeper first so the Home key has more than one level to clear.
    s.send(DOWN);
    std::thread::sleep(Duration::from_millis(120));
    s.send(ENTER); // into Find a fighter (deep)
    s.wait_for("Home › Database › Find a fighter");
    s.send(HOME);
    let home = s.wait_for("↑↓ move · ⏎ select · ^C quit");
    assert_eq!(
        breadcrumb(&home),
        "Home",
        "the Home key should clear the stack back to the root menu:\n{home}"
    );

    send_quit(&mut s);
    assert!(s.wait_clean_exit(), "process should exit cleanly on Ctrl+C");
}

/// 3a. DATABASE - "Find a fighter" path: Home -> Database -> Find a fighter ->
///     type "adesa" to NARROW the live fuzzy list to "Israel Adesanya" -> Enter
///     to open his profile, which shows a LAYMAN stat phrase (from stats_text).
///
///     The search ranks over every fighter in the database (7 here), including
///     the two with no fights who are not on the predictor's roster.
#[test]
fn database_find_a_fighter_path() {
    let mut s = Session::spawn_trained();
    wait_home(&s);

    // Home -> Database (Down once, Enter).
    home_select_and_enter(&mut s, 1);
    s.wait_for("Choose a path");
    // Database -> "Find a fighter" (Down once, Enter).
    s.send(DOWN);
    std::thread::sleep(Duration::from_millis(120));
    s.send(ENTER);
    s.wait_for("Search");

    // With an empty query every fighter in the database is listed.
    let full = s.wait_for("Fighters (7)");
    for name in [
        "Israel Adesanya",
        "Alex Pereira",
        "Jon Jones",
        "Conor McGregor",
    ] {
        assert!(
            full.contains(name),
            "the unfiltered list should include {name}:\n{full}"
        );
    }

    // Type a query that only matches Adesanya, then wait for the unambiguous
    // count==1 marker before asserting so we never read a stale pre-narrow frame.
    s.send("adesa");
    let narrowed = s.wait_for("Fighters (1)");
    assert!(
        narrowed.contains("Israel Adesanya"),
        "the single remaining match should be Adesanya:\n{narrowed}"
    );
    // The other names must be gone from the RESULTS LIST (scoped to the left
    // pane; they can legitimately appear in the right-hand profile later).
    let list = results_list_region(&narrowed);
    assert!(
        !list.contains("Robert Whittaker") && !list.contains("Alex Pereira"),
        "'adesa' should filter the other names OUT of the list:\n{list}"
    );

    // Enter opens Adesanya's profile.
    s.send(ENTER);
    s.wait_for("Career stats");
    let screen = s.wait_for("Striking accuracy");
    // A plain-English explanation phrase taken verbatim from stats_text::explain
    // (str_acc -> "...cleaner, more precise punching and kicking.").
    assert!(
        screen.contains("more precise punching"),
        "expected the layman explanation for striking accuracy:\n{screen}"
    );
    assert!(
        screen.contains("Record:"),
        "profile header should show a Record line:\n{screen}"
    );

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 3a2. DATABASE - typing `q` into Find a fighter searches (Joaquin Buckley)
///      instead of quitting. Quit is Ctrl+C only.
#[test]
fn search_query_can_contain_q() {
    let mut s = Session::spawn_trained();
    wait_home(&s);

    home_select_and_enter(&mut s, 1);
    s.wait_for("Choose a path");
    s.send(DOWN);
    std::thread::sleep(Duration::from_millis(120));
    s.send(ENTER);
    s.wait_for("Search");
    s.wait_for("Fighters (7)");

    s.send("q");
    let narrowed = s.wait_for("Fighters (1)");
    assert!(
        narrowed.contains("Joaquin Buckley"),
        "typing q should search for Joaquin Buckley, not quit:\n{narrowed}"
    );
    let list = results_list_region(&narrowed);
    assert!(
        !list.contains("Israel Adesanya")
            && !list.contains("Alex Pereira")
            && !list.contains("Robert Whittaker"),
        "q should filter the other names OUT of the list:\n{list}"
    );

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 3b. DATABASE — "Browse events" path: Home -> Database -> Browse events ->
///     open the seeded event (UFC 287) -> see its FIGHTS. Proves the second DB
///     path end-to-end (events list -> a card -> the fight row).
#[test]
fn database_browse_events_path() {
    let mut s = Session::spawn_trained();
    wait_home(&s);

    // Home -> Database (Down once, Enter).
    home_select_and_enter(&mut s, 1);
    s.wait_for("Choose a path");
    // Database -> "Browse events" is the first sub-menu option (already selected).
    s.send(ENTER);

    // Events list shows the seeded numbered card.
    let events = s.wait_for("Home › Database › Events");
    assert!(
        events.contains("UFC 287"),
        "the events list should contain the seeded UFC 287:\n{events}"
    );
    assert!(
        events.contains("Events (1)"),
        "the events list should report exactly 1 seeded event:\n{events}"
    );

    // Open the highlighted event -> its fight card.
    s.send(ENTER);
    let card = s.wait_for("Home › Database › Events › Fight card");
    // The seeded fight renders as "<winner> def. <loser>" with its method/round.
    let fights = s.wait_for("Israel Adesanya def. Alex Pereira");
    assert!(
        fights.contains("Israel Adesanya def. Alex Pereira"),
        "the card should list the seeded fight:\n{fights}"
    );
    assert!(
        fights.contains("KO/TKO"),
        "the fight row should carry its finish method:\n{fights}"
    );
    // The card header names the event we opened.
    assert!(
        card.contains("UFC 287"),
        "the fight-card header should name the opened event:\n{card}"
    );

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 4. PREDICT: reach Predict from the menu, pick two roster fighters, and assert
///    the predictor's win split, both method cards and the tale of the tape.
///
///    Commit flow:
///      - Entering Predict focuses slot A over the sorted roster (Pereira,
///        Adesanya, Buckley, Whittaker, Aspinall); Down once + Enter commits A =
///        Israel Adesanya and moves focus to slot B.
///      - Slot B's pool is Adesanya's ELIGIBLE opponents only: Pereira,
///        Buckley and Whittaker. Aspinall (heavyweight, two divisions away) is
///        filtered out, proving the gate is applied before picking.
///      - Typing "whit" narrows B to Whittaker; Enter commits it and the
///        prediction runs.
#[test]
fn predict_shows_probability_and_tale() {
    let fixture = Fixture::trained();
    let expected = fixture.expected(ADESANYA, WHITTAKER);
    let mut s = Session::spawn(fixture);
    wait_home(&s);

    // Home -> Predict (Down twice -> index 2, Enter).
    home_select_and_enter(&mut s, 2);
    s.wait_for("Fighter A");
    let roster = results_list_region(&s.wait_for("Matches (5)"));
    for name in ROSTER {
        assert!(
            roster.contains(name),
            "slot A should list {name}:\n{roster}"
        );
    }

    s.send(DOWN);
    s.send(ENTER);
    s.wait_for("✓ Israel Adesanya");

    // Slot B: only Adesanya's eligible opponents.
    let pool = s.wait_for("Matches (3)");
    assert!(
        pool.contains("Alex Pereira")
            && pool.contains("Joaquin Buckley")
            && pool.contains(WHITTAKER),
        "slot B should offer Adesanya's eligible opponents:\n{pool}"
    );
    assert!(
        !pool.contains("Tom Aspinall"),
        "Aspinall (two divisions away) must be filtered out of slot B:\n{pool}"
    );
    s.send("whit");
    s.wait_for("Matches (1)");
    s.send(ENTER);
    s.wait_for("✓ Robert Whittaker");

    // The prediction renders the predictor's own numbers.
    let screen = s.wait_for(&expected.card_titles()[1]);
    for want in expected
        .card_titles()
        .iter()
        .chain(&expected.best_paths())
        .chain([&expected.pct_a, &expected.pct_b])
    {
        assert!(
            screen.contains(want.as_str()),
            "missing {want:?}:\n{screen}"
        );
    }
    assert!(
        screen.contains("Win probability"),
        "the Win probability pane should render:\n{screen}"
    );

    // Tale-of-the-tape rows for both fighters, with the predictor's values.
    let tale = s.wait_for("Tale of the tape");
    for want in ["Record", "Elo rating", "Reach", "Divisions", "Middleweight"] {
        assert!(tale.contains(want), "tale should include {want:?}:\n{tale}");
    }
    assert!(
        tale.contains(&expected.prediction.a.tale.record),
        "tale should show Adesanya's pre-fight record {:?}:\n{tale}",
        expected.prediction.a.tale.record
    );

    // An eligible matchup never shows refusal vocabulary.
    let lower = tale.to_lowercase();
    for forbidden in ["refused", "ineligible", "not allowed", "cross-"] {
        assert!(
            !lower.contains(forbidden),
            "completed prediction must not show any refusal message ({forbidden:?}):\n{tale}"
        );
    }

    // Ctrl+Backspace clears both committed slots and the result in one action.
    s.send(CTRL_BACKSPACE);
    let cleared = s.wait_for("Choose two fighters");
    assert!(
        !cleared.contains("✓ Israel Adesanya") && !cleared.contains("✓ Robert Whittaker"),
        "Ctrl+Backspace should drop both committed picks:\n{cleared}"
    );
    assert!(
        !cleared.contains("Win probability"),
        "Ctrl+Backspace should clear the prediction result:\n{cleared}"
    );

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// Commits Adesanya in slot A and Whittaker in slot B (see
/// [`predict_shows_probability_and_tale`] for the pools involved).
fn pick_adesanya_vs_whittaker(s: &mut Session) {
    home_select_and_enter(s, 2);
    s.wait_for("Matches (5)");
    s.send(DOWN);
    s.send(ENTER);
    s.wait_for("✓ Israel Adesanya");
    s.wait_for("Matches (3)");
    s.send("whit");
    s.wait_for("Matches (1)");
    s.send(ENTER);
    s.wait_for("✓ Robert Whittaker");
}

/// 4c. PREDICT - RELOAD: a model reload re-reads the held upcoming card from
///     the database, and a reload that finds no model keeps both picks and says
///     how to get one.
#[test]
fn predict_state_follows_a_model_reload() {
    let mut s = Session::spawn(Fixture::trained().with_upcoming_card());
    wait_home(&s);
    pick_adesanya_vs_whittaker(&mut s);
    s.send(CTRL_U);
    s.wait_for("Tom Aspinall vs Robert Whittaker");

    s.fixture.db.execute(
        "UPDATE fights SET winner_name = 'Alex Pereira' \
         WHERE winner_name = 'Tom Aspinall' AND loser_name = 'Robert Whittaker'",
    );
    s.send(HOME);
    wait_home(&s);
    home_select_and_enter(&mut s, 3);
    s.send(CTRL_L);
    s.wait_for("Model loaded");
    s.send(HOME);
    wait_home(&s);
    home_select_and_enter(&mut s, 2);
    s.wait_for("2. Alex Pereira");

    std::fs::remove_file(&s.fixture.model).expect("remove the model");
    s.send(HOME);
    wait_home(&s);
    home_select_and_enter(&mut s, 3);
    s.send(CTRL_L);
    s.wait_for("NO MODEL - train one");
    s.send(HOME);
    wait_home(&s);
    home_select_and_enter(&mut s, 2);
    s.send(LEFT);
    let screen = s.wait_for("Prediction unavailable");
    for want in [
        "✓ Israel Adesanya",
        "✓ Robert Whittaker",
        "train one on the Model screen",
    ] {
        assert!(screen.contains(want), "should show {want:?}:\n{screen}");
    }

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 4b. PREDICT on a short 80x30 terminal: the win split and BOTH fighters'
///     method cards still render (the cards outrank the info box for space).
#[test]
fn predict_short_terminal_keeps_both_method_cards() {
    let fixture = Fixture::trained();
    let expected = fixture.expected(ADESANYA, WHITTAKER);
    let mut s = Session::spawn_sized_fixture(fixture, 30, 80);
    wait_home(&s);
    pick_adesanya_vs_whittaker(&mut s);

    let screen = s.wait_for(&expected.card_titles()[1]);
    let gauge = format!("{} | {}", expected.pct_a, expected.pct_b);
    for want in expected
        .card_titles()
        .iter()
        .chain(&expected.best_paths())
        .chain([&gauge])
    {
        assert!(
            screen.contains(want.as_str()),
            "missing {want:?} at 80x30:\n{screen}"
        );
    }

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 4s. PREDICT - after both fighters are picked (query empty), typing `s`
///     searches instead of opening the snapshot picker.
#[test]
fn predict_s_types_into_search_not_snapshot() {
    let mut s = Session::spawn_trained();
    wait_home(&s);
    pick_adesanya_vs_whittaker(&mut s);
    s.wait_for("Win probability");

    // Slot B stays focused; none of its candidates contains an "s".
    s.send("s");
    let searched = s.wait_for("Matches (0)");
    assert!(
        !searched.contains("Current  (latest version)"),
        "typing s after both picks must search, not open the snapshot picker:\n{searched}"
    );
    assert!(
        searched.contains("✓ Israel Adesanya") && searched.contains("✓ Robert Whittaker"),
        "typing s should leave the committed picks in place:\n{searched}"
    );

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 4r. PREDICT - Ctrl+R opens the radar overlay for both committed fighters;
///     Esc closes it and the prediction result is still there.
#[test]
fn predict_radar_overlay_two_fighters() {
    let mut s = Session::spawn_trained();
    wait_home(&s);
    pick_adesanya_vs_whittaker(&mut s);
    s.wait_for("Win probability");

    s.send(CTRL_R);
    let radar = s.wait_for("Radar shape");
    assert!(
        radar.contains("Israel Adesanya") && radar.contains("Robert Whittaker"),
        "radar title should name both fighters:\n{radar}"
    );
    for label in ["SLpM", "Acc", "Def", "TDd", "Sub"] {
        assert!(
            radar.contains(label),
            "radar should show axis label {label}:\n{radar}"
        );
    }

    s.send(ESC);
    let back = s.wait_until_absent("Radar shape");
    assert!(
        back.contains("Win probability"),
        "Esc should return to the predict result:\n{back}"
    );

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 4r2. FIND-A-FIGHTER - Ctrl+R opens radar for the highlighted fighter; Esc
///      returns to the list. Opening the profile and Ctrl+R works there too.
#[test]
fn find_a_fighter_radar_overlay() {
    let mut s = Session::spawn_trained();
    wait_home(&s);

    home_select_and_enter(&mut s, 1);
    s.wait_for("Choose a path");
    s.send(DOWN);
    std::thread::sleep(Duration::from_millis(120));
    s.send(ENTER);
    s.wait_for("Search");
    s.send("adesa");
    s.wait_for("Fighters (1)");
    s.wait_for("Israel Adesanya");

    s.send(CTRL_R);
    let radar = s.wait_for("Radar shape");
    assert!(
        radar.contains("Israel Adesanya"),
        "radar title should name the highlighted fighter:\n{radar}"
    );
    assert!(
        radar.contains("SLpM") && radar.contains("TDd") && radar.contains("Sub"),
        "radar should show axis labels:\n{radar}"
    );

    s.send(ESC);
    s.wait_until_absent("Radar shape");
    s.wait_for("Fighters (1)");

    s.send(ENTER);
    s.wait_for("Career stats");
    s.send(CTRL_R);
    let profile_radar = s.wait_for("Radar shape");
    assert!(
        profile_radar.contains("SLpM") && profile_radar.contains("TDd"),
        "profile radar should show axis labels:\n{profile_radar}"
    );

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 4a. PREDICT - UPCOMING CARD: with a future event in the scraped DB, Ctrl+U
///     predicts every scheduled bout on it. Adesanya vs Whittaker gets odds;
///     Aspinall vs Whittaker is refused by the weight-class gate (a heavyweight
///     against a middleweight), and the row says why.
#[test]
fn predict_upcoming_card_from_scraped_future_event() {
    let fixture = Fixture::trained().with_upcoming_card();
    let expected = fixture.expected(ADESANYA, WHITTAKER);
    let mut s = Session::spawn(fixture);
    wait_home(&s);

    home_select_and_enter(&mut s, 2);
    s.wait_for("Matches (5)");

    s.send(CTRL_U);
    let card = s.wait_for("Upcoming card predictions");
    assert!(
        card.contains("UFC Future Night"),
        "the upcoming-card pane should name the future event:\n{card}"
    );
    assert!(
        card.contains("2099-01-10") && card.contains("Test City"),
        "the upcoming-card pane should show date and location:\n{card}"
    );

    let results = s.wait_for("Predicted 1/2 fights");
    assert!(
        results.contains(&expected.pct_a) && results.contains(&expected.pct_b),
        "the allowed bout should show the predictor's odds ({} / {}):\n{results}",
        expected.pct_a,
        expected.pct_b
    );
    assert!(
        results.contains("Tom Aspinall vs Robert Whittaker")
            && results.contains("not predicted: too far apart"),
        "the refused bout should explain the weight-class gate:\n{results}"
    );

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 4b. PREDICT - WEIGHT-CLASS filter: ⇥ (Tab) cycles a selector over the
///     classes some roster fighter has fought in, lightest first, and the
///     selected class filters slot A's candidate pool by membership:
///       * All weight classes -> all 5 roster fighters.
///       * Welterweight -> Buckley + Whittaker.
///       * Middleweight -> Adesanya, Pereira + Whittaker.
///       * Heavyweight  -> Aspinall + Pereira.
#[test]
fn predict_weight_class_filters_candidate_pool() {
    let mut s = Session::spawn_trained();
    wait_home(&s);

    home_select_and_enter(&mut s, 2);
    s.wait_for("Fighter A");

    let sel = s.wait_for("All weight classes");
    assert!(
        sel.contains("Welterweight (2)")
            && sel.contains("Middleweight (3)")
            && sel.contains("Heavyweight (2)"),
        "the class selector should list the populated classes with member counts:\n{sel}"
    );
    s.wait_for("Matches (5)");

    for (class, count, members, outsiders) in [
        (
            "Welterweight",
            2,
            &["Joaquin Buckley", "Robert Whittaker"][..],
            &["Israel Adesanya", "Tom Aspinall"][..],
        ),
        (
            "Middleweight",
            3,
            &["Alex Pereira", "Israel Adesanya", "Robert Whittaker"][..],
            &["Joaquin Buckley", "Tom Aspinall"][..],
        ),
        (
            "Heavyweight",
            2,
            &["Alex Pereira", "Tom Aspinall"][..],
            &["Israel Adesanya", "Robert Whittaker"][..],
        ),
    ] {
        s.send(TAB);
        s.wait_for(&format!("Weight class: {class}"));
        let list = results_list_region(&s.wait_for(&format!("Matches ({count})")));
        for name in members {
            assert!(list.contains(name), "{class} should list {name}:\n{list}");
        }
        for name in outsiders {
            assert!(
                !list.contains(name),
                "{class} must filter {name} out:\n{list}"
            );
        }
    }

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 4c. PREDICT - WEIGHT-CLASS composes with ELIGIBILITY on slot B: with
///     Middleweight selected, commit slot A = Adesanya. Slot B's pool is then
///     in-class AND eligible: Pereira and Whittaker. Buckley is eligible
///     (one division away) but has never fought at Middleweight, and Aspinall
///     fails both filters, so neither is offered.
#[test]
fn predict_weight_class_composes_with_eligibility() {
    let fixture = Fixture::trained();
    let expected = fixture.expected(ADESANYA, WHITTAKER);
    let mut s = Session::spawn(fixture);
    wait_home(&s);

    home_select_and_enter(&mut s, 2);
    s.wait_for("All weight classes");
    s.send(TAB);
    s.send(TAB);
    s.wait_for("Weight class: Middleweight");
    // In-class pool, sorted: Pereira, Adesanya, Whittaker.
    s.wait_for("Matches (3)");
    s.send(DOWN);
    s.send(ENTER);
    s.wait_for("✓ Israel Adesanya");

    // Slot B's list is in the right half; slot A is committed, so no other
    // candidate list is on screen.
    let pool = s.wait_for("Matches (2)");
    assert!(
        pool.contains("Alex Pereira") && pool.contains(WHITTAKER),
        "slot B should offer the in-class eligible opponents:\n{pool}"
    );
    assert!(
        !pool.contains("Joaquin Buckley") && !pool.contains("Tom Aspinall"),
        "slot B must exclude out-of-class and ineligible fighters:\n{pool}"
    );
    s.send("whit");
    s.wait_for("Matches (1)");
    s.send(ENTER);
    s.wait_for("✓ Robert Whittaker");

    let screen = s.wait_for(&expected.card_titles()[0]);
    assert!(
        screen.contains("Win probability") && screen.contains(&expected.pct_b),
        "the composed matchup should produce the predictor's split:\n{screen}"
    );
    let lower = screen.to_lowercase();
    for forbidden in ["refused", "ineligible", "not allowed"] {
        assert!(
            !lower.contains(forbidden),
            "a composed in-class eligible matchup must not show a refusal ({forbidden:?}):\n{screen}"
        );
    }

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 5. SCRAPE - chips + NO-FREEZE + spinner + streaming + completion.
///
///    Home -> Scrape; assert the "Full: OFF" chip, press Ctrl+F and assert it flips to
///    "Full: ON" INSTANTLY; press Enter to run the (stub) scraper. WHILE it runs
///    we prove the UI is NOT frozen: the loading overlay's braille SPINNER glyph
///    advances between two timed captures AND the streamed log/progress arrives
///    PROGRESSIVELY (we catch a mid-run "saved event 1/3" before the later
///    "saved event 3/3"). Finally the app's own completion marker appears.
///
///    The stub scraper sleeps briefly between lines (see stub_scraper.sh) so this
///    mid-run state is reliably observable on the 100ms UI tick.
#[test]
fn scrape_chips_no_freeze_and_streams() {
    let mut s = Session::spawn_trained();
    wait_home(&s);

    // Home -> Scrape (first option, already highlighted; just Enter).
    s.send(ENTER);
    let opts = s.wait_for("Scraper options");
    // The full-rescrape chip starts OFF.
    assert!(
        opts.contains("Full: OFF"),
        "the Full chip should start OFF:\n{opts}"
    );

    // Ctrl+F flips the chip to ON instantly (chip is re-rendered the next frame).
    s.send(CTRL_F);
    let on = s.wait_for("Full: ON");
    assert!(
        on.contains("Full: ON"),
        "pressing Ctrl+F should flip the chip to Full: ON:\n{on}"
    );
    // Flip it back OFF so the next run is the cheap incremental scrape.
    s.send(CTRL_F);
    s.wait_for("Full: OFF");

    // RUN: Enter launches the async job + the loading overlay.
    s.send(ENTER);

    // The overlay is up: the spinner panel reports the job is "running" and the
    // overlay footer switches to the running-job hint (proof the job started and
    // the body was replaced by the loading overlay).
    let running = s.wait_for("running");
    assert!(
        running.contains("running… · ^C quit"),
        "the footer should show the running-job hint while the scrape runs:\n{running}"
    );

    // NO-FREEZE PROOF #1 — progressive streaming: an early progress line is
    // visible BEFORE the run finishes. (If the loop were blocked, all lines would
    // appear at once only after the process exited.)
    let early = s.wait_for("saved event 1/3");
    assert!(
        early.contains("scanning events"),
        "the scraper banner line should stream in early:\n{early}"
    );

    // NO-FREEZE PROOF #2 — the spinner is advancing. The overlay's only motion is
    // the braille spinner in the Status panel, which the still-ticking event loop
    // re-renders every frame (driven by wall-clock time). We SAMPLE the live spinner
    // glyph repeatedly across a window that spans many animation frames and assert it
    // takes on MORE THAN ONE distinct value. A frozen event loop can only ever render
    // a single glyph, so >1 distinct glyph is exactly the liveness signal — and
    // sampling many times (rather than diffing two fixed captures) makes this immune
    // to braille-cycle aliasing AND scheduling jitter. We re-confirm the job is still
    // RUNNING so we never sample a finished (frozen "✓") overlay.
    s.wait_for("running");
    let mut spinner_glyphs = std::collections::HashSet::new();
    let spin_start = Instant::now();
    while spin_start.elapsed() < Duration::from_millis(700) {
        let g = overlay_spinner(&s.screen());
        if !g.is_empty() {
            spinner_glyphs.insert(g);
        }
        if spinner_glyphs.len() >= 2 {
            break; // already proved it advanced; no need to keep sampling.
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(
        !spinner_glyphs.is_empty(),
        "the running overlay should show a braille spinner glyph:\n{}",
        s.screen()
    );
    assert!(
        spinner_glyphs.len() >= 2,
        "the braille spinner must ADVANCE while the job runs (event loop not frozen); \
         saw only {spinner_glyphs:?} across the sampling window"
    );

    // Streaming continues to the final progress line.
    s.wait_for("saved event 3/3");

    // Completion: the app appends its own finish marker after the job exits OK.
    // (kind.label() == "Scraping", so the marker is "$ Scraping finished OK".)
    let done = s.wait_for("Scraping finished OK");
    assert!(
        done.contains("Scraping finished OK"),
        "the app should report the scrape finished OK:\n{done}"
    );
    // The finished overlay stays up until dismissed; the footer offers dismissal.
    let dismissable = s.wait_for("Esc/⏎ dismiss");
    assert!(
        dismissable.contains("Esc/⏎ dismiss"),
        "the finished log should be dismissable via Esc/Enter:\n{dismissable}"
    );

    // Dismiss the finished log -> back on the Scrape options screen.
    s.send(ENTER);
    s.wait_for("Scraper options");

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 5c. SCRAPE - LIVE WORKERS: the scraper's --progress=json events drive a
///     worker panel in the overlay (busy workers with their job, label and
///     elapsed time, the stage's progress in the title), the JSON never leaks
///     into the log, and the panel reports the final tally when the run ends.
#[test]
fn scrape_shows_live_workers_and_the_final_tally() {
    let mut s = Session::spawn_trained();
    wait_home(&s);
    s.send(ENTER);
    s.wait_for("Scraper options");
    s.send(ENTER);

    let busy = s.wait_for("Workers 2/2 busy");
    for want in ["#00 ● fight", "UFC Stub Night · bout 1/2", "#01 ● fight"] {
        assert!(
            busy.contains(want),
            "the worker panel should show {want:?}:\n{busy}"
        );
    }
    let progressed = s.wait_for("events 1/3");
    assert!(
        progressed.contains("Workers"),
        "the panel title should carry the stage's progress:\n{progressed}"
    );

    let done =
        s.wait_for("Workers · finished: 0 new fighters, 0 refreshed, 3 new events, 0 failed");
    assert!(
        !done.contains("{\"type\""),
        "progress events must not leak into the log:\n{done}"
    );
    assert!(
        done.contains("saved event 3/3"),
        "plain lines still reach the log:\n{done}"
    );

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 5b. PROGRESS BUG (Goal A): once the stub job COMPLETES, the progress bar must
///     STOP and show a finished/100% state — it must NOT keep cycling 0->100.
///
///     We run the scrape to completion (waiting for the app's own
///     "Scraping finished OK" marker), then capture the Status+Progress strip
///     TWICE ~350ms apart. With the bug, the indeterminate sweep would keep
///     advancing and the two captures would differ; with the fix the strip is
///     STABLE (identical) and shows the done/100% markers. The completed log
///     stays up until dismissed (Esc/Enter).
#[test]
fn progress_bar_stops_and_shows_done_on_completion() {
    let mut s = Session::spawn_trained();
    wait_home(&s);

    // Home -> Scrape (first option) -> run.
    s.send(ENTER);
    s.wait_for("Scraper options");
    s.send(ENTER);

    // Let it run to completion: the app appends its finish marker after exit OK.
    s.wait_for("Scraping finished OK");
    // The finished overlay exposes the dismiss hint (proof the job is DONE, not
    // still running).
    let done = s.wait_for("Esc/⏎ dismiss");
    assert!(
        done.contains("Esc/⏎ dismiss"),
        "the finished overlay should be dismissable:\n{done}"
    );

    // The progress/status strip must show the FINISHED state, not "running".
    let region1 = overlay_progress(&s.screen());
    assert!(
        region1.contains("done"),
        "the finished progress strip should show a done state:\n{region1}"
    );
    assert!(
        region1.contains("100%"),
        "the finished progress bar should read 100%:\n{region1}"
    );
    assert!(
        !region1.contains("working"),
        "the bar must not still show the indeterminate 'working…' state:\n{region1}"
    );

    // STABILITY: capture again after a delay spanning many animation frames. With
    // the old bug the indeterminate sweep would keep moving; with the fix the
    // strip is frozen, so the two captures are IDENTICAL.
    std::thread::sleep(Duration::from_millis(350));
    let region2 = overlay_progress(&s.screen());
    assert_eq!(
        region1, region2,
        "the progress strip must be STABLE (stopped) after completion — it kept \
         animating.\n--- capture 1 ---\n{region1}\n--- capture 2 ---\n{region2}"
    );

    // The completed log is still visible until dismissed.
    s.wait_for("saved event 3/3");

    // Dismiss -> back on the Scrape options screen.
    s.send(ENTER);
    s.wait_for("Scraper options");

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// FRESH CHECKOUT: with no database the TUI still starts, says so on every
/// data screen, and picks the database up after the first scrape creates it.
#[test]
fn starts_without_a_database_and_picks_it_up_after_a_scrape() {
    const EMPTY: &str = "No database yet: run a scrape from the Scrape screen";
    let fixture = Fixture::untrained();
    let dir = tempfile::tempdir().expect("scrape temp dir");
    let db = dir.path().join("ufc.db");
    // A scraper that, like the real one, creates the database.
    let scraper = dir.path().join("scraper.sh");
    std::fs::write(
        &scraper,
        format!(
            "#!/bin/sh\ncp '{}'* '{}/'\nmv '{}/{}' '{}'\nexec '{}'\n",
            fixture.db.path().display(),
            dir.path().display(),
            dir.path().display(),
            fixture.db.path().file_name().unwrap().to_str().unwrap(),
            db.display(),
            fixtures_dir().join("stub_scraper.sh").display(),
        ),
    )
    .expect("write scraper");
    std::fs::set_permissions(
        &scraper,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .expect("make scraper executable");
    let env = vec![
        ("MMA_DB".to_string(), db.display().to_string()),
        ("MMA_MODEL".to_string(), fixture.model.display().to_string()),
        ("MMA_SCRAPER".to_string(), scraper.display().to_string()),
    ];
    let mut s = Session::spawn_with(fixture, env);

    wait_home(&s);
    let home = s.wait_for(EMPTY);
    assert!(home.contains("no data yet"), "{home}");

    home_select_and_enter(&mut s, 1);
    let database = s.wait_for("Home › Database");
    assert!(database.contains(EMPTY), "{database}");
    // Enter opens nothing, so one Esc is back home.
    s.send(ENTER);
    std::thread::sleep(Duration::from_millis(200));
    s.send(ESC);
    wait_home(&s);

    s.send(HOME);
    home_select_and_enter(&mut s, 2);
    let predict = s.wait_for("Home › Predict");
    assert!(predict.contains(EMPTY), "{predict}");
    s.send(CTRL_U);
    s.send(HOME);
    wait_home(&s);
    assert!(!db.exists(), "the TUI must never create the database");

    s.send(ENTER);
    s.wait_for("Scraper options");
    s.send(ENTER);
    s.wait_for("Scraping finished OK");
    let done = s.wait_until_absent("no data yet");
    assert!(done.contains("events 1"), "{done}");
    s.send(HOME);
    wait_home(&s);
    s.wait_for("UFC 287");

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

/// 6. QUIT restores the terminal: Ctrl-C (global quit) yields a successful exit
///    and PTY EOF. The binary installs a panic/exit hook that restores the
///    alt-screen, so a clean exit is the observable signal that teardown ran.
#[test]
fn quit_restores_terminal() {
    let mut s = Session::spawn_trained();
    wait_home(&s);

    // Ctrl-C is the always-on global quit; verify a clean, successful exit.
    s.send(CTRL_C);
    assert!(
        s.wait_clean_exit(),
        "process must exit with success status after Ctrl-C on Home"
    );
    assert!(s.saw_eof(), "PTY should reach EOF after the child exits");
}

/// Extract the loading overlay's STATUS + PROGRESS strip — every rendered line
/// from the "Status" panel through the "Progress" gauge, up to (but excluding)
/// the "Output" log panel. Box-drawing frame chars are stripped so two captures
/// differ ONLY when the actual status/progress CONTENT changes. Used by the
/// progress-bug test to prove the bar STOPS (is stable) once the job is done.
fn overlay_progress(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().collect();
    let Some(start) = lines.iter().position(|l| l.contains("Status")) else {
        return String::new();
    };
    let mut out: Vec<String> = Vec::new();
    for l in lines.iter().skip(start) {
        if l.contains("Output (") {
            break;
        }
        let inner: String = l
            .chars()
            .filter(|c| !matches!(c, '│' | '┌' | '┐' | '└' | '┘' | '─'))
            .collect();
        let inner = inner.trim();
        if !inner.is_empty() {
            out.push(inner.to_string());
        }
    }
    out.join("\n")
}

/// The set of braille spinner glyphs the loading overlay cycles through (mirrors
/// `anim::SPINNER_FRAMES`). Used to scrape the live spinner glyph off the rendered
/// Status panel so the no-freeze test can prove it ADVANCES.
const SPINNER_GLYPHS: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

/// Extract the loading overlay's live braille SPINNER glyph from the rendered
/// "Status" panel (the head reads e.g. "⠋ Scraping…  running  3s" while running).
/// Returns the spinner char as a one-char String, or empty if no spinner glyph is
/// on screen (e.g. the overlay isn't up, or the job already finished and the
/// spinner froze to a static "✓"). Scanning for the known braille glyphs makes the
/// scrape robust to surrounding text/layout.
fn overlay_spinner(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().collect();
    // The Status + Progress panels share the same rows (a horizontal split), so the
    // border row carrying " Status " also carries " Progress ". Start scanning from
    // that row and stop at the "Output" log panel below; the spinner glyph sits on
    // the content line just under the border, on the left (Status) half.
    let Some(start) = lines.iter().position(|l| l.contains("Status")) else {
        return String::new();
    };
    for l in lines.iter().skip(start) {
        if l.contains("Output (") {
            break;
        }
        if let Some(g) = l.chars().find(|c| SPINNER_GLYPHS.contains(c)) {
            return g.to_string();
        }
    }
    String::new()
}

/// 7. MODEL - with no model trained yet, the header and the Model screen say
///    so and Predict explains why it has no roster. Enter on the Model screen
///    trains a model in-process: the overlay streams the training stages and
///    the hold-out report, and once dismissed the screen shows the new model's
///    metrics while Predict gains its roster and re-predicts the upcoming card
///    it was already showing.
#[test]
fn model_screen_trains_a_model_in_process() {
    let mut s = Session::spawn(Fixture::untrained().with_upcoming_card());
    wait_home(&s);
    s.wait_for("model: not trained");

    // Home -> Predict: no roster without a model.
    home_select_and_enter(&mut s, 2);
    s.wait_for("Roster unavailable");
    s.send(CTRL_U);
    s.wait_for("skipped: train one on the Model screen");
    s.send(HOME);
    wait_home(&s);

    // Home -> Model (Down three times).
    home_select_and_enter(&mut s, 3);
    s.wait_for("NO MODEL - train one");
    s.wait_for("No metrics yet.");

    s.send(ENTER);
    let log = s.wait_for_with_timeout("finished OK", Duration::from_secs(30));
    for want in ["fitting logistic", "Temporal split", "Saved model"] {
        assert!(
            log.contains(want),
            "training log should show {want:?}:\n{log}"
        );
    }

    s.send(ESC);
    let ready = s.wait_for("MODEL READY");
    for want in [
        "Per-model hold-out",
        "logistic",
        "baseline: higher Elo",
        "Test accuracy",
    ] {
        assert!(
            ready.contains(want),
            "Model screen should show {want:?}:\n{ready}"
        );
    }
    s.wait_for("model: ready");

    // Predict now offers the full roster, and the held card has been redone.
    s.send(HOME);
    wait_home(&s);
    home_select_and_enter(&mut s, 2);
    s.wait_for("Matches (5)");
    let card = s.wait_for("not predicted: too far apart");
    assert!(
        !card.contains("train one on the Model screen"),
        "the card should be re-predicted on the new model:\n{card}"
    );

    send_quit(&mut s);
    assert!(s.wait_clean_exit());
}

// =========================================================================== //
// REAL-STACK SMOKE TEST (ignored by default).
//
// Drives the binary against the real data/ufc.db and the real trained model,
// with no fixtures. Run with: `cargo test --test e2e -- --ignored`.
// =========================================================================== //

/// REAL-STACK SMOKE (ignored by default): the TUI against the real
/// `data/ufc.db` and the real trained `data/predictor.json`. Predicts Israel
/// Adesanya vs Robert Whittaker and checks the result surface, including a
/// Divisions row with a human-readable division name.
#[test]
#[ignore = "real stack: needs data/ufc.db and a trained data/predictor.json (run with `cargo test --test e2e -- --ignored`)"]
fn real_stack_smoke() {
    let real_db = repo_root().join("data").join("ufc.db");
    let real_model = repo_root().join("data").join("predictor.json");
    if !real_db.is_file() || !real_model.is_file() {
        eprintln!("real_stack_smoke: skipping; missing {real_db:?} or {real_model:?}");
        return;
    }

    // The fixture is unused except to satisfy the session's ownership; the env
    // points the binary at the real files.
    let env = vec![
        ("MMA_DB".to_string(), real_db.display().to_string()),
        ("MMA_MODEL".to_string(), real_model.display().to_string()),
    ];
    let mut s = Session::spawn_with(Fixture::untrained(), env);
    wait_home(&s);
    s.wait_for_with_timeout("model: ready", Duration::from_secs(30));

    home_select_and_enter(&mut s, 2);
    s.wait_for("Fighter A");
    s.send("adesanya");
    s.wait_for("Adesanya");
    s.send(ENTER);
    s.wait_for("Fighter B");
    s.send("whittaker");
    s.wait_for("Whittaker");
    s.send(ENTER);

    s.wait_for("Win probability");
    let screen = s.wait_for("Tale of the tape");
    for want in ["%", "Elo rating", "Divisions", "Middleweight"] {
        assert!(
            screen.contains(want),
            "real prediction should show {want:?}:\n{screen}"
        );
    }

    s.send(ESC);
    s.send(HOME);
    s.wait_for("↑↓ move · ⏎ select · ^C quit");
    s.send(CTRL_C);
    assert!(
        s.wait_clean_exit(),
        "real-stack session should exit cleanly"
    );
}

// Reference the rarely-used key constants so `-D unused` stays quiet even if a
// future edit removes their only use; keeps the encoding table self-documenting.
#[allow(dead_code)]
fn _key_table_is_referenced() {
    let _ = (
        LEFT,
        RIGHT,
        TAB,
        UP,
        ESC,
        ENTER,
        CTRL_C,
        CTRL_R,
        CTRL_P,
        CTRL_S,
        CTRL_U,
        CTRL_F,
        CTRL_T,
        CTRL_L,
        CTRL_BACKSPACE,
        BACKSPACE,
        HOME,
    );
}
