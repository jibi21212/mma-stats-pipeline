//! Predict screen renderer.
//!
//! Reached from the Home menu. Two fighter pickers with live fuzzy autocomplete
//! sit on top; below them a fight-poster style VS banner, the win-probability
//! split + gauge, an "If X wins" method card for EACH fighter, and a side-by-side
//! tale-of-the-tape with plain-English stat explanations (via `stats_text`).
//!
//! ELIGIBILITY: once a slot is committed, the OTHER slot's candidate POOL is the
//! set of eligible opponents under the same `EligibilityRules` the predictor
//! enforces, so an ineligible opponent can never be picked. The "matchup not
//! allowed" branch is therefore only a DEFENSIVE fallback (it does show on the
//! upcoming-card view, whose pairings come from the database). Low-confidence
//! (allowed) cases are still surfaced inline.
//!
//! Key handling lives in `app::predict`; these modules only render. The
//! persistent footer (controls) is drawn by `ui::mod`, so we never draw our own.
//! All state is read from `app.predict` (the migrated `PredictState`).

mod card;
mod pickers;
mod result;
mod selector;
mod snapshot;
mod tale;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::App;
use crate::ui::titled_block;

use pickers::render_pickers;
use result::render_output;
use selector::render_class_selector;
use snapshot::render_snapshot_picker;

/// Accent for fighter A throughout the screen (corner, gauge, tale).
pub(super) const ACCENT_A: Color = Color::Green;

/// Accent for fighter B throughout the screen.
pub(super) const ACCENT_B: Color = Color::Red;

/// Render the Predict screen into `area`.
pub fn render(frame: &mut Frame, area: Rect, app: &App) {
    // class selector (fixed) | pickers (fixed) | VS banner (fixed) | output (rest)
    let [class, pickers, banner, output] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(11),
        Constraint::Length(3),
        Constraint::Min(0),
    ])
    .areas(area);

    render_class_selector(frame, class, app);
    render_pickers(frame, pickers, app);
    render_banner(frame, banner, app);
    render_output(frame, output, app);

    // The snapshot picker is a modal overlay drawn last, over everything.
    if app.predict.picker_open {
        render_snapshot_picker(frame, area, app);
    }
}

/// A compact "A  VS  B" banner that frames the matchup like a fight poster.
fn render_banner(frame: &mut Frame, area: Rect, app: &App) {
    let a = app.predict.name_a.as_deref().unwrap_or("—");
    let b = app.predict.name_b.as_deref().unwrap_or("—");
    let line = Line::from(vec![
        Span::styled(
            a.to_string(),
            Style::default().fg(ACCENT_A).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "   VS   ",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            b.to_string(),
            Style::default().fg(ACCENT_B).add_modifier(Modifier::BOLD),
        ),
    ])
    .alignment(Alignment::Center);
    let p = Paragraph::new(line).block(titled_block("Tale of the tape"));
    frame.render_widget(p, area);
}

/// Format a probability (0..1) as a percent, or "-" when non-finite.
pub(super) fn pct(p: f64) -> String {
    if p.is_finite() {
        format!("{:.0}%", p * 100.0)
    } else {
        "-".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pct_formats_finite_and_missing() {
        assert_eq!(pct(0.0), "0%");
        assert_eq!(pct(0.5), "50%");
        assert_eq!(pct(1.0), "100%");
        // rounds to whole percent
        assert_eq!(pct(0.476), "48%");
        // non-finite renders as a dash, never "NaN%"
        assert_eq!(pct(f64::NAN), "-");
        assert_eq!(pct(f64::INFINITY), "-");
    }
}
