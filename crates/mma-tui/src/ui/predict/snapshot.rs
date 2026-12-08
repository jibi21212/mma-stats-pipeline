//! The snapshot picker overlay: drill into a fighter's career.

use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Clear, List, ListItem, ListState};

use super::{ACCENT_A, ACCENT_B};
use crate::app::{App, PredictSlot};
use crate::ui::titled_block;

/// Modal overlay listing a fighter's selectable snapshots: Current, Prime, then
/// each past fight. Row 0/1 are the anchors; rows 2.. mirror `picker_snaps`.
pub(super) fn render_snapshot_picker(frame: &mut Frame, area: Rect, app: &App) {
    let p = &app.predict;
    let (slot_name, accent) = match p.picker_slot {
        PredictSlot::A => (p.name_a.as_deref().unwrap_or("Fighter A"), ACCENT_A),
        PredictSlot::B => (p.name_b.as_deref().unwrap_or("Fighter B"), ACCENT_B),
    };
    let popup = centered_rect(72, 80, area);

    let mut items: Vec<ListItem> = Vec::with_capacity(p.picker_snaps.len() + 2);
    items.push(ListItem::new("Current  (latest version)"));
    items.push(ListItem::new("Prime  (best self)"));
    for s in &p.picker_snaps {
        let star = if s.is_prime { "  ★prime" } else { "" };
        items.push(ListItem::new(format!(
            "{}  {} vs {:<22} {:>7}  Elo {:.0}  streak {}{star}",
            s.date,
            s.result(),
            s.opponent,
            s.record,
            s.elo,
            s.win_streak
        )));
    }

    let title =
        format!("Snapshot: {slot_name}   (↑↓ pick · ←→ switch fighter · ⏎ use · esc/^S close)");
    let list = List::new(items)
        .block(titled_block(&title).border_style(Style::default().fg(accent)))
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");
    let mut state = ListState::default();
    state.select(Some(p.picker_selected));

    frame.render_widget(Clear, popup); // clear whatever is underneath
    frame.render_stateful_widget(list, popup, &mut state);
}

/// A centered sub-rectangle `percent_x` × `percent_y` of `area`.
fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let [v] = Layout::vertical([Constraint::Percentage(percent_y)])
        .flex(Flex::Center)
        .areas(area);
    let [h] = Layout::horizontal([Constraint::Percentage(percent_x)])
        .flex(Flex::Center)
        .areas(v);
    h
}
