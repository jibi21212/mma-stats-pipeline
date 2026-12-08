//! The weight-class chip row.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::App;
use crate::ui::titled_block;

/// A single-line chip row: "All weight classes" followed by every class some
/// roster fighter has fought in, with the active selection highlighted. When
/// the chips overflow the row it scrolls to keep the selected chip in view,
/// with `‹` / `›` marking hidden chips. ⇥ cycles the chips (see the footer);
/// the fighter pickers below reflect the active filter.
pub(super) fn render_class_selector(frame: &mut Frame, area: Rect, app: &App) {
    let selected = app.predict.weight_class; // None = "All weight classes"
    let on = Style::default()
        .fg(Color::Black)
        .bg(Color::Cyan)
        .add_modifier(Modifier::BOLD);
    let off = Style::default().fg(Color::Gray);

    let mut chips = vec![" All weight classes ".to_string()];
    chips.extend(app.eligibility.weight_classes.iter().map(|wc| {
        let count = app.eligibility.in_class(wc, &app.roster).len();
        format!(" {} ({count}) ", wc.name)
    }));
    let active = selected.map_or(0, |i| i + 1);
    let widths: Vec<usize> = chips.iter().map(|c| c.chars().count()).collect();
    let inner = usize::from(area.width.saturating_sub(2));
    let shown = visible_chips(&widths, active, inner);

    let mut spans: Vec<Span> = Vec::new();
    if shown.start > 0 {
        spans.push(Span::styled(MORE_LEFT, off));
    }
    for i in shown.clone() {
        if i > shown.start {
            spans.push(Span::raw(CHIP_GAP));
        }
        spans.push(Span::styled(
            chips[i].clone(),
            if i == active { on } else { off },
        ));
    }
    if shown.end < chips.len() {
        spans.push(Span::styled(MORE_RIGHT, off));
    }

    let title = match app.selected_weight_class() {
        Some(wc) => format!("Weight class: {} (⇥ change)", wc.name),
        None => "Weight class: All (⇥ change)".to_string(),
    };
    frame.render_widget(
        Paragraph::new(Line::from(spans)).block(titled_block(&title)),
        area,
    );
}

const CHIP_GAP: &str = " ";

const MORE_LEFT: &str = "‹ ";

const MORE_RIGHT: &str = " ›";

/// The run of chips to show in `available` columns: as many as fit, starting
/// as far left as possible while keeping chip `active` visible. Room for the
/// overflow markers is reserved whenever chips are hidden on that side.
fn visible_chips(widths: &[usize], active: usize, available: usize) -> std::ops::Range<usize> {
    let gap = CHIP_GAP.chars().count();
    let marker = MORE_LEFT.chars().count();
    let span_width = |range: std::ops::Range<usize>| -> usize {
        let chips: usize = widths[range.clone()].iter().sum();
        let left = if range.start > 0 { marker } else { 0 };
        let right = if range.end < widths.len() { marker } else { 0 };
        chips + gap * range.len().saturating_sub(1) + left + right
    };
    let mut start = 0;
    while start < active && span_width(start..active + 1) > available {
        start += 1;
    }
    let mut end = (active + 1).min(widths.len());
    while end < widths.len() && span_width(start..end + 1) <= available {
        end += 1;
    }
    start..end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chips_that_fit_are_all_shown() {
        assert_eq!(visible_chips(&[10, 10, 10], 0, 40), 0..3);
        assert_eq!(visible_chips(&[10, 10, 10], 2, 40), 0..3);
    }

    #[test]
    fn overflowing_chips_scroll_to_keep_the_active_one_visible() {
        let widths = [10; 6];
        // From the left: chips 0..2 plus the right marker fit in 25 columns.
        assert_eq!(visible_chips(&widths, 0, 25), 0..2);
        // Chip 4 active: it must be shown, with markers on both sides.
        let shown = visible_chips(&widths, 4, 25);
        assert!(shown.contains(&4), "{shown:?}");
        assert!(shown.start > 0 && shown.end < widths.len(), "{shown:?}");
        // The last chip active: no right marker needed.
        assert_eq!(visible_chips(&widths, 5, 25).end, 6);
    }
}
