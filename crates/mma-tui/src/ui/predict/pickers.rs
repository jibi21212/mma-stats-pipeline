//! The two fighter slots and their fuzzy candidate lists.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph, Wrap};

use super::{ACCENT_A, ACCENT_B};
use crate::app::{App, PredictSlot};
use crate::ui::{focusable_block, titled_block};

pub(super) fn render_pickers(frame: &mut Frame, area: Rect, app: &App) {
    let [slot_a, slot_b] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(area);
    render_slot(frame, slot_a, app, PredictSlot::A);
    render_slot(frame, slot_b, app, PredictSlot::B);
}

fn render_slot(frame: &mut Frame, area: Rect, app: &App, slot: PredictSlot) {
    let focused = app.predict.slot == slot;
    let (chosen, label, accent) = match slot {
        PredictSlot::A => (app.predict.name_a.as_deref(), "Fighter A", ACCENT_A),
        PredictSlot::B => (app.predict.name_b.as_deref(), "Fighter B", ACCENT_B),
    };

    let [header, body] = Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).areas(area);

    // Header shows the chosen name, or the live query when this slot is focused.
    let header_line = if let Some(name) = chosen {
        Line::from(vec![
            Span::styled("✓ ", Style::default().fg(accent)),
            Span::styled(
                name.to_string(),
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ),
        ])
    } else if focused {
        Line::from(vec![
            Span::raw(app.predict.query.as_str()),
            Span::styled("▏", Style::default().fg(Color::Cyan)),
        ])
    } else {
        Line::styled("(not selected)", Style::default().fg(Color::DarkGray))
    };
    let head = Paragraph::new(header_line).block(focusable_block(label, focused));
    frame.render_widget(head, header);

    // Candidate list only for the focused slot (autocomplete).
    if focused {
        if let Err(reason) = app.engine.require() {
            let hint = Paragraph::new(Line::styled(
                format!("Roster unavailable: {reason}."),
                Style::default().fg(Color::Yellow),
            ))
            .block(titled_block("Matches"))
            .wrap(Wrap { trim: true });
            frame.render_widget(hint, body);
            return;
        }
        let items: Vec<ListItem> = app
            .predict
            .candidates
            .iter()
            .take(200)
            .map(|n| ListItem::new(n.as_str()))
            .collect();
        let count = app.predict.candidates.len();
        let list = List::new(items)
            .block(titled_block(&format!("Matches ({count})")))
            .highlight_style(
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )
            .highlight_symbol("▶ ");
        let mut state = ListState::default();
        if count > 0 {
            state.select(Some(app.predict.selected.min(count - 1)));
        }
        frame.render_stateful_widget(list, body, &mut state);
    } else {
        let hint = Paragraph::new(Line::styled(
            "Press ←/→ to focus this slot, then type to search.",
            Style::default().fg(Color::DarkGray),
        ))
        .block(titled_block("Matches"))
        .wrap(Wrap { trim: true });
        frame.render_widget(hint, body);
    }
}
