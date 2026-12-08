//! PURE animation frame generators (no terminal I/O) — frame counter in, lines
//! out — so every animation is unit-testable without a `Frame` or a terminal.
//!
//! All functions are PURE: the same `frame` (and `width`) always yields the same
//! output, no globals.
//!
//! Animation timing: `frame` is a TIME-DERIVED animation clock advanced by the
//! event loop toward [`ANIM_FPS`] (see `App::anim_frame` / `App::on_tick`), so
//! animation speed is constant regardless of the redraw rate. Every generator
//! stays a pure `frame -> output` function.
//!
//! Contract (return types are FROZEN; the bodies fill in the art):
//! - [`spinner_frame`]: one braille spinner glyph from `⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏`. This is the
//!   ONLY motion the loading overlay shows (there is no fighter animation).
//! - [`mma_intro`]: a ONE-SHOT left-to-right reveal of chunky block-letter
//!   "MMA", framed as a fight poster, fitting within `width` columns. (Kept as
//!   plain `Vec<String>`; the home screen colors it — do NOT regress it.)
//! - [`intro_done`]: true once the one-shot intro has fully revealed.
//! - [`indeterminate_progress`]: a monotonic, non-resetting progress fraction for
//!   jobs that report no `N/M` count (drives the loading bar's indeterminate arm).

/// The braille spinner cycle, exposed so callers/tests can reason about length.
pub const SPINNER_FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

/// Target animation frame rate. The event loop derives the integer animation
/// `frame` index from wall-clock elapsed time at this rate (see
/// `App::anim_frame`), so the spinner/intro play at a constant speed no matter
/// how often the screen is actually redrawn. ~30 fps reads as smooth motion
/// while keeping the redraw cost modest.
pub const ANIM_FPS: u64 = 30;

/// Number of intro animation FRAMES (at [`ANIM_FPS`]) the one-shot intro runs
/// before [`intro_done`] returns true. Shared with `App`/`ui::home`/tests so
/// there is one source of truth.
///
/// Sized so the intro lasts ~1.2s at 30 fps (the reveal "looks great" at this
/// pace and the e2e intro assertions only require that blocks reveal then
/// hold, which this preserves).
pub const INTRO_TICKS: usize = 36;

// ---------------------------------------------------------------------------
// Spinner
// ---------------------------------------------------------------------------

/// One braille spinner glyph for `frame` (cycles through [`SPINNER_FRAMES`]).
/// PURE.
pub fn spinner_frame(frame: usize) -> char {
    SPINNER_FRAMES[frame % SPINNER_FRAMES.len()]
}

// ---------------------------------------------------------------------------
// MMA intro poster
// ---------------------------------------------------------------------------

/// Chunky block-letter rows for "MMA". `#` marks a filled cell; spaces are
/// gaps. Five rows tall; rendered with `█` for the fill. Every row is the same
/// length so column-by-column reveal math is exact.
const MMA_ART: [&str; 5] = [
    "#   # #   #  ### ",
    "## ## ## ## #   #",
    "# # # # # # #####",
    "#   # #   # #   #",
    "#   # #   # #   #",
];

/// Total columns in the block-letter art (all [`MMA_ART`] rows share this).
const ART_COLS: usize = 17;

/// Reveal the whole logo a couple ticks before [`INTRO_TICKS`] so the finished
/// poster lingers briefly before the menu replaces it.
const REVEAL_TICKS: usize = INTRO_TICKS - 4;

/// One-shot block-letter "MMA" intro revealed left-to-right, sized to `width`.
///
/// At `frame == 0` nothing is revealed; each successive frame slams in more
/// columns from the left. Once `frame >= REVEAL_TICKS` the full logo is shown
/// (so [`intro_done`] and the static-logo path in `ui::home` both display the
/// complete poster). The art is wrapped in a fight-poster frame and clamped to
/// `width` columns. PURE.
pub fn mma_intro(frame: usize, width: usize) -> Vec<String> {
    // How many of the ART_COLS columns are revealed so far (0..=ART_COLS).
    let revealed = if frame >= REVEAL_TICKS {
        ART_COLS
    } else {
        // Linear slam-in across REVEAL_TICKS ticks.
        ((frame * ART_COLS) / REVEAL_TICKS.max(1)).min(ART_COLS)
    };

    // Build each art row, replacing not-yet-revealed columns with spaces and
    // filled cells with the block glyph.
    let art_rows: Vec<String> = MMA_ART
        .iter()
        .map(|row| {
            // Pad/clamp each source row to exactly ART_COLS so the poster frame
            // is always a perfect rectangle, even if the art is later edited.
            (0..ART_COLS)
                .map(|col| {
                    let ch = row.chars().nth(col).unwrap_or(' ');
                    if col >= revealed {
                        ' '
                    } else if ch == '#' {
                        '█'
                    } else {
                        ' '
                    }
                })
                .collect::<String>()
        })
        .collect();

    // Frame the art as a fight poster. The inner content is ART_COLS wide; add
    // a 1-space inner margin on each side, then a box border.
    let inner_w = ART_COLS + 2; // one space padding each side
    let top = format!("╔{}╗", "═".repeat(inner_w));
    let bottom = format!("╚{}╝", "═".repeat(inner_w));
    let blank_inner = format!("║ {} ║", " ".repeat(ART_COLS));

    let mut lines: Vec<String> = Vec::with_capacity(MMA_ART.len() + 4);
    lines.push(top);
    lines.push(blank_inner.clone());
    for row in &art_rows {
        lines.push(format!("║ {row} ║"));
    }
    lines.push(blank_inner);
    lines.push(bottom);

    // Clamp every line to `width` columns (by character count, since `█`/box
    // glyphs are multi-byte but single-column).
    if width > 0 {
        for line in &mut lines {
            if line.chars().count() > width {
                *line = line.chars().take(width).collect();
            }
        }
    }
    lines
}

/// True once the one-shot intro has fully played (>= [`INTRO_TICKS`] frames).
/// PURE.
pub fn intro_done(frame: usize) -> bool {
    frame >= INTRO_TICKS
}

// ---------------------------------------------------------------------------
// Indeterminate progress
// ---------------------------------------------------------------------------

/// Time constant (seconds) for the indeterminate progress curve: the bar reaches
/// ~63% at `τ` seconds elapsed, ~86% at `2τ`, ~95% near `3τ`. Tuned so a typical
/// multi-second job (a model train, a scrape with no per-item count) reads as
/// "well underway" without ever claiming to be finished. Tweak this ONE number to
/// make the bar feel snappier (smaller) or more patient (larger).
const INDETERMINATE_TAU_SECS: f64 = 14.0;

/// Ceiling the running indeterminate bar approaches but never crosses, leaving
/// visible headroom so the snap to 100% on completion is unmistakable.
const INDETERMINATE_CEIL: f64 = 0.95;

/// Progress fraction (`0.0..=`[`INDETERMINATE_CEIL`]) for a job that reports NO
/// `N/M` count, derived from wall-clock `elapsed_secs`. It rises MONOTONICALLY and
/// never resets — an exponential approach `1 - e^(-t/τ)` that decelerates as it
/// climbs and is capped below 1.0. Replaces the old `frame % 30` sawtooth that
/// swept 0→100→0 on a loop. PURE: the same `elapsed_secs` always maps to the same
/// fraction; the renderer reads the clock and the math stays here, testable.
pub fn indeterminate_progress(elapsed_secs: f64) -> f64 {
    let t = elapsed_secs.max(0.0);
    let approach = 1.0 - (-t / INDETERMINATE_TAU_SECS).exp();
    approach.min(INDETERMINATE_CEIL)
}

#[cfg(test)]
mod tests;
