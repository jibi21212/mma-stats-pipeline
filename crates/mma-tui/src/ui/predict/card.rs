//! The upcoming-card view: one line per scheduled bout.

use mma_ml::prediction::Verdict;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::{ACCENT_A, ACCENT_B, pct};
use crate::app::{App, UpcomingFightPrediction};
use crate::ui::titled_block;

pub(super) fn render_upcoming_card(frame: &mut Frame, area: Rect, app: &App) {
    if let Some(err) = &app.predict.card_error {
        let p = Paragraph::new(vec![
            Line::styled(
                "Upcoming card unavailable",
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            ),
            Line::raw(""),
            Line::raw(err.clone()),
        ])
        .block(titled_block("Upcoming card predictions"))
        .wrap(Wrap { trim: true });
        frame.render_widget(p, area);
        return;
    }

    let Some(event) = &app.predict.card_event else {
        let p = Paragraph::new("Press ^U to predict the next scraped upcoming card.")
            .block(titled_block("Upcoming card predictions"))
            .wrap(Wrap { trim: true });
        frame.render_widget(p, area);
        return;
    };

    let rows = &app.predict.card_predictions;
    let predicted = rows.iter().filter(|row| row.is_predicted()).count();
    let date = event.date.as_deref().unwrap_or("date unknown");
    let location = event.location.as_deref().unwrap_or("location unknown");

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                event.title.clone(),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  {date}  {location}"),
                Style::default().fg(Color::Gray),
            ),
        ]),
        Line::styled(
            format!("Predicted {predicted}/{} fights", rows.len()),
            Style::default().fg(Color::DarkGray),
        ),
        Line::raw(""),
    ];

    for (idx, row) in rows.iter().enumerate() {
        lines.push(card_prediction_line(idx + 1, row));
    }

    let p = Paragraph::new(lines)
        .block(titled_block("Upcoming card predictions"))
        .wrap(Wrap { trim: true });
    frame.render_widget(p, area);
}

fn card_prediction_line(idx: usize, row: &UpcomingFightPrediction) -> Line<'static> {
    let a = row.fighter_a.as_deref().unwrap_or("Unknown");
    let b = row.fighter_b.as_deref().unwrap_or("Unknown");

    if let Some(res) = &row.result {
        return match &res.verdict {
            Verdict::Allowed { prob_a, prob_b, .. } => Line::from(vec![
                Span::styled(format!("{idx:>2}. "), Style::default().fg(Color::DarkGray)),
                Span::styled(a.to_string(), Style::default().fg(ACCENT_A)),
                Span::raw(format!(" {}  |  ", pct(*prob_a))),
                Span::styled(b.to_string(), Style::default().fg(ACCENT_B)),
                Span::raw(format!(" {}", pct(*prob_b))),
            ]),
            Verdict::Refused { reason, .. } => Line::from(vec![
                Span::styled(format!("{idx:>2}. "), Style::default().fg(Color::DarkGray)),
                Span::styled(format!("{a} vs {b}"), Style::default().fg(Color::Yellow)),
                Span::styled(
                    format!("  not predicted: {reason}"),
                    Style::default().fg(Color::Gray),
                ),
            ]),
        };
    }

    let label = match (&row.fighter_a, &row.fighter_b) {
        (Some(a), Some(b)) => format!("{a} vs {b}"),
        _ => row
            .fight
            .weight_class
            .clone()
            .unwrap_or_else(|| "fight row".to_string()),
    };
    let err = row.error.as_deref().unwrap_or("prediction failed");
    Line::from(vec![
        Span::styled(format!("{idx:>2}. "), Style::default().fg(Color::DarkGray)),
        Span::styled(label, Style::default().fg(Color::Yellow)),
        Span::styled(
            format!("  skipped: {err}"),
            Style::default().fg(Color::Gray),
        ),
    ])
}
