//! The side-by-side tale of the tape.

use mma_ml::prediction::{Corner, Prediction, TaleOfTape};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::{ACCENT_A, ACCENT_B};
use crate::stats_text;
use crate::ui::titled_block;

pub(super) fn render_tale(frame: &mut Frame, area: Rect, res: &Prediction) {
    // Below borders + one row there is nothing to read, only a dangling border.
    if area.height < 3 {
        return;
    }
    let [a_area, b_area] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(area);
    render_tale_col(frame, a_area, &res.a, ACCENT_A);
    render_tale_col(frame, b_area, &res.b, ACCENT_B);
}

fn render_tale_col(frame: &mut Frame, area: Rect, corner: &Corner, accent: Color) {
    let block = titled_block(&corner.name).border_style(Style::default().fg(accent));
    let p = Paragraph::new(tale_lines(&corner.tale))
        .block(block)
        .wrap(Wrap { trim: true });
    frame.render_widget(p, area);
}

fn tale_lines(t: &TaleOfTape) -> Vec<Line<'static>> {
    let or_dash = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
    let divisions = if t.divisions.is_empty() {
        "-".to_string()
    } else {
        t.divisions.join(", ")
    };
    vec![
        tape_line("Record", t.record.clone()),
        tape_stat("Elo rating", "elo", Some(t.elo)),
        tape_stat("Age", "age", t.age),
        tape_stat("Reach", "reach_in", t.reach_in),
        tape_stat("Height", "height_in", t.height_in),
        tape_line("Stance", or_dash(&t.stance)),
        tape_stat("Recent win rate", "recent_winrate", Some(t.recent_winrate)),
        tape_stat("Form (trend)", "form_delta", Some(t.form_delta)),
        tape_stat("Layoff", "layoff_days", Some(t.layoff_days)),
        tape_line("Divisions", divisions),
    ]
}

/// A tale line whose value is a numeric stat — uses stats_text for units.
fn tape_stat(label: &str, key: &str, value: Option<f64>) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<16}"), Style::default().fg(Color::Gray)),
        Span::styled(
            stats_text::describe(key, value),
            Style::default().add_modifier(Modifier::BOLD),
        ),
    ])
}

/// A tale line whose value is already a string.
fn tape_line(label: &str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<16}"), Style::default().fg(Color::Gray)),
        Span::styled(value, Style::default().add_modifier(Modifier::BOLD)),
    ])
}
