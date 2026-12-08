//! Unit tests for `anim`.

use super::*;

// --- spinner -----------------------------------------------------------

#[test]
fn spinner_cycles_through_all_frames() {
    for (i, &expected) in SPINNER_FRAMES.iter().enumerate() {
        assert_eq!(spinner_frame(i), expected);
    }
    // Wraps around.
    assert_eq!(spinner_frame(SPINNER_FRAMES.len()), SPINNER_FRAMES[0]);
    assert_eq!(spinner_frame(SPINNER_FRAMES.len() + 3), SPINNER_FRAMES[3]);
}

#[test]
fn spinner_uses_only_braille_glyphs() {
    for f in 0..100 {
        assert!(SPINNER_FRAMES.contains(&spinner_frame(f)));
    }
}

// --- intro_done --------------------------------------------------------

#[test]
fn intro_done_flips_after_intro_ticks() {
    assert!(!intro_done(0));
    assert!(!intro_done(INTRO_TICKS - 1));
    assert!(intro_done(INTRO_TICKS));
    assert!(intro_done(INTRO_TICKS + 1000));
}

// --- indeterminate_progress -------------------------------------------

#[test]
fn indeterminate_progress_starts_empty_and_never_resets() {
    // The whole point of the fix: sampled across a long run it only ever goes
    // UP. The old sawtooth went 0→~1→0 repeatedly; this must not.
    assert_eq!(
        indeterminate_progress(0.0),
        0.0,
        "should start empty at t=0"
    );
    let mut prev = 0.0;
    let mut t = 0.0;
    while t <= 120.0 {
        let cur = indeterminate_progress(t);
        assert!(
            cur >= prev,
            "progress went backwards at t={t}: {cur} < {prev}"
        );
        prev = cur;
        t += 0.5;
    }
}

#[test]
fn indeterminate_progress_stays_below_full() {
    // Always leaves headroom for the completion snap to 100%, even very late,
    // and clamps negative/zero input to 0.
    for &t in &[-3.0, 0.0, 5.0, 14.0, 60.0, 600.0, 10_000.0] {
        let r = indeterminate_progress(t);
        assert!(
            (0.0..=INDETERMINATE_CEIL).contains(&r),
            "out of range at t={t}: {r}"
        );
    }
    // It climbs decisively past the midpoint within a few τ.
    assert!(indeterminate_progress(INDETERMINATE_TAU_SECS) > 0.5);
    assert!(indeterminate_progress(10_000.0) >= INDETERMINATE_CEIL - 1e-9);
}

// --- mma_intro ---------------------------------------------------------

#[test]
fn mma_intro_is_pure() {
    assert_eq!(mma_intro(7, 40), mma_intro(7, 40));
}

#[test]
fn mma_intro_frame_zero_reveals_no_blocks() {
    let lines = mma_intro(0, 80);
    let joined = lines.join("\n");
    assert!(!lines.is_empty());
    assert!(
        !joined.contains('█'),
        "frame 0 should not have revealed any block glyphs yet: {joined}"
    );
}

#[test]
fn mma_intro_reveals_progressively_left_to_right() {
    // The count of revealed block glyphs is monotonically non-decreasing as
    // the frame advances, and strictly increases at least once.
    let blocks = |f: usize| {
        mma_intro(f, 80)
            .join("")
            .chars()
            .filter(|&c| c == '█')
            .count()
    };
    let mut prev = blocks(0);
    let mut grew = false;
    for f in 1..=REVEAL_TICKS {
        let cur = blocks(f);
        assert!(cur >= prev, "reveal went backwards at frame {f}");
        if cur > prev {
            grew = true;
        }
        prev = cur;
    }
    assert!(grew, "reveal never added any blocks");
}

#[test]
fn mma_intro_completes_and_stays_complete() {
    let full = mma_intro(REVEAL_TICKS, 80);
    // Once revealed, later frames render the same finished poster.
    assert_eq!(mma_intro(INTRO_TICKS, 80), full);
    assert_eq!(mma_intro(INTRO_TICKS * 4, 80), full);
    // The finished logo contains all the filled cells of the art.
    let want = MMA_ART
        .iter()
        .map(|r| r.matches('#').count())
        .sum::<usize>();
    let got = full.join("").chars().filter(|&c| c == '█').count();
    assert_eq!(got, want, "completed poster should reveal every block");
}

#[test]
fn mma_intro_lines_have_uniform_width_per_frame() {
    // Within a single frame every line should be the same display width
    // (the poster frame is a rectangle).
    for f in [0, 1, 5, REVEAL_TICKS / 2, REVEAL_TICKS, INTRO_TICKS] {
        let lines = mma_intro(f, 200);
        let w = lines[0].chars().count();
        for line in &lines {
            assert_eq!(
                line.chars().count(),
                w,
                "non-uniform line width at frame {f}: {line:?}"
            );
        }
    }
}

#[test]
fn mma_intro_respects_width_clamp() {
    let narrow = mma_intro(INTRO_TICKS, 6);
    for line in &narrow {
        assert!(line.chars().count() <= 6, "line exceeded width: {line:?}");
    }
    // width 0 must not panic and must still return lines.
    let zero = mma_intro(INTRO_TICKS, 0);
    assert!(!zero.is_empty());
}

// --- spinner ---------------------------------------------------------------

#[test]
fn spinner_cycles_and_wraps() {
    for (i, &want) in SPINNER_FRAMES.iter().enumerate() {
        assert_eq!(spinner_frame(i), want);
    }
    assert_eq!(spinner_frame(SPINNER_FRAMES.len()), SPINNER_FRAMES[0]);
}

#[test]
fn spinner_only_emits_known_braille_glyphs() {
    // Matches the spec's exact braille sequence ⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏.
    let expected: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
    assert_eq!(SPINNER_FRAMES, expected);
    for f in 0..256usize {
        assert!(SPINNER_FRAMES.contains(&spinner_frame(f)));
    }
}

#[test]
fn spinner_advances_within_an_e2e_capture_window() {
    // The e2e no-freeze test captures the running overlay twice ~300ms apart (= ~9
    // frames at 30 fps) and asserts the SPINNER glyph CHANGED. With a 10-glyph
    // cycle, any offset of 1..=9 frames lands on a DIFFERENT glyph (the cycle only
    // returns to the same glyph after a full 10 frames). ~9 frames sits safely
    // inside that window. Prove it for every phase: from every starting frame, the
    // glyph 7..=9 frames later differs.
    for f in 0..SPINNER_FRAMES.len() {
        for delta in 7..=9usize {
            assert_ne!(
                spinner_frame(f),
                spinner_frame(f + delta),
                "spinner at frame {f} should differ from frame {} (~300ms later)",
                f + delta
            );
        }
    }
}

#[test]
fn anim_fps_is_a_smooth_target() {
    // The time-based animation clock targets a high-but-sane frame rate.
    assert!(
        (24..=60).contains(&ANIM_FPS),
        "ANIM_FPS should target smooth motion (~30 fps), got {ANIM_FPS}"
    );
}

// --- intro_done ------------------------------------------------------------

#[test]
fn intro_done_is_a_clean_threshold() {
    assert!(!intro_done(0));
    assert!(!intro_done(INTRO_TICKS - 1));
    assert!(intro_done(INTRO_TICKS));
    assert!(intro_done(usize::MAX));
}

// --- mma_intro -------------------------------------------------------------

#[test]
fn mma_intro_progressively_reveals_and_completes() {
    let blocks = |f: usize, w: usize| {
        mma_intro(f, w)
            .join("")
            .chars()
            .filter(|&c| c == '█')
            .count()
    };
    let w = 80;
    // Nothing revealed at the very start.
    assert_eq!(blocks(0, w), 0);
    // Monotonic non-decreasing reveal up to completion.
    let mut prev = 0;
    let mut grew_at_least_once = false;
    for f in 0..=INTRO_TICKS {
        let cur = blocks(f, w);
        assert!(cur >= prev, "reveal regressed at frame {f}");
        if cur > prev {
            grew_at_least_once = true;
        }
        prev = cur;
    }
    assert!(grew_at_least_once, "intro never revealed anything");
    // Fully revealed by the time the intro is done, and it stays put.
    let done = mma_intro(INTRO_TICKS, w);
    assert!(done.join("").contains('█'));
    assert_eq!(mma_intro(INTRO_TICKS * 5, w), done);
}

#[test]
fn mma_intro_lines_uniform_width_within_each_frame() {
    for f in [0usize, 1, 4, 10, INTRO_TICKS, INTRO_TICKS * 2] {
        let lines = mma_intro(f, 200);
        assert!(!lines.is_empty(), "empty intro at frame {f}");
        let w = lines[0].chars().count();
        for line in &lines {
            assert_eq!(
                line.chars().count(),
                w,
                "non-uniform intro width at frame {f}: {line:?}"
            );
        }
    }
}

#[test]
fn mma_intro_respects_width_and_is_deterministic() {
    for w in [0usize, 1, 4, 6, 12, 40, 200] {
        let a = mma_intro(INTRO_TICKS, w);
        let b = mma_intro(INTRO_TICKS, w);
        assert_eq!(a, b, "non-deterministic at width {w}");
        assert!(!a.is_empty(), "empty intro at width {w}");
        if w > 0 {
            for line in &a {
                assert!(
                    line.chars().count() <= w,
                    "line exceeded width {w}: {line:?}"
                );
            }
        }
    }
}

#[test]
fn mma_intro_no_panic_at_extremes() {
    let _ = mma_intro(0, 0);
    let _ = mma_intro(usize::MAX, 0);
    let _ = mma_intro(usize::MAX, 1);
    let _ = mma_intro(usize::MAX, usize::MAX);
}
