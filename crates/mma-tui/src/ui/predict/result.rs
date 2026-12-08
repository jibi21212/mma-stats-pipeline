//! The result pane: win split, gauge, "If X wins" method cards and refusals.

use mma_ml::method::MethodProbabilities;
use mma_ml::prediction::{Prediction, Verdict};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Gauge, Paragraph, Wrap};

use super::card::render_upcoming_card;
use super::tale::render_tale;
use super::{ACCENT_A, ACCENT_B, pct};
use crate::app::{App, PredictView};
use crate::ui::titled_block;

pub(super) fn render_output(frame: &mut Frame, area: Rect, app: &App) {
    if app.predict.view == PredictView::UpcomingCard {
        render_upcoming_card(frame, area, app);
        return;
    }

    if let Some(err) = &app.predict.error {
        let p = Paragraph::new(vec![
            Line::styled(
                "Prediction unavailable",
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            ),
            Line::raw(""),
            Line::raw(err.clone()),
        ])
        .block(titled_block("Result"))
        .wrap(Wrap { trim: true });
        frame.render_widget(p, area);
        return;
    }

    let Some(res) = &app.predict.result else {
        let msg = if app.predict.both_selected() {
            "Both fighters chosen — running prediction..."
        } else {
            "Choose two fighters above to run a prediction. \
             Type to fuzzy-search, ↑↓ to pick, ⏎ to choose, ←→ to switch slots."
        };
        let p = Paragraph::new(msg)
            .block(titled_block("Result"))
            .wrap(Wrap { trim: true });
        frame.render_widget(p, area);
        return;
    };

    let info = info_lines(res);
    let Verdict::Allowed {
        prob_a,
        prob_b,
        low_confidence,
        methods,
        ..
    } = &res.verdict
    else {
        // Defensive refusal: just the explanation, then the tale.
        let [info_area, tale_area] = Layout::vertical([
            Constraint::Length(info.len() as u16 + 2),
            Constraint::Min(0),
        ])
        .areas(area);
        render_info(frame, info_area, info);
        render_tale(frame, tale_area, res);
        return;
    };

    let rows = result_rows(area.height, info.len() as u16, WIN_CARD_ROWS);
    let [info_area, gauge_area, method_area, tale_area] = Layout::vertical([
        Constraint::Length(rows.info),
        Constraint::Length(rows.gauge),
        Constraint::Length(rows.method),
        Constraint::Min(0),
    ])
    .areas(area);
    let info_hidden = rows.info == 0;
    if !info_hidden {
        render_info(frame, info_area, info);
    }
    let odds = Odds {
        a: &res.a.name,
        b: &res.b.name,
        prob_a: *prob_a,
        prob_b: *prob_b,
    };
    render_gauge(frame, gauge_area, &odds, info_hidden && *low_confidence);
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
            .areas(method_area);
    render_win_card(
        frame,
        left,
        odds.a,
        odds.prob_a,
        &methods.a_given_win,
        &methods.a,
        ACCENT_A,
    );
    render_win_card(
        frame,
        right,
        odds.b,
        odds.prob_b,
        &methods.b_given_win,
        &methods.b,
        ACCENT_B,
    );
    render_tale(frame, tale_area, res);
}

/// Both names and win probabilities of an allowed matchup.
struct Odds<'a> {
    a: &'a str,
    b: &'a str,
    prob_a: f64,
    prob_b: f64,
}

/// Rows of the 3-line-per-fighter "If X wins" cards (border + 3 methods + best path).
const WIN_CARD_ROWS: u16 = 6;

/// Rows of a complete tale-of-the-tape column (borders + one line per stat).
const TALE_ROWS: u16 = 12;

/// How many terminal rows each result block gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ResultRows {
    info: u16,
    gauge: u16,
    method: u16,
}

/// Split `height` rows between the result blocks, most important first so a
/// short terminal still shows who wins and how: the method cards (which carry
/// each fighter's win % in their titles), then a 1-row gauge, then the "Win
/// probability" box (`info_lines` + borders, all or nothing). The tale of the
/// tape takes whatever is left; the gauge only grows to 3 rows once the whole
/// tale fits beside it.
fn result_rows(height: u16, info_lines: u16, method_rows: u16) -> ResultRows {
    let mut rem = height;
    let method = method_rows.min(rem);
    rem -= method;
    let mut gauge = rem.min(1);
    rem -= gauge;
    let info_need = info_lines + 2;
    let info = if rem >= info_need { info_need } else { 0 };
    rem -= info;
    if gauge == 1 && rem >= TALE_ROWS + 2 {
        gauge = 3;
    }
    ResultRows {
        info,
        gauge,
        method,
    }
}

/// The "Win probability" box content: snapshot labels, the win split (or the
/// refusal), the low-confidence warning, and the model metadata.
fn info_lines(res: &Prediction) -> Vec<Line<'static>> {
    let mut lines: Vec<Line> = Vec::new();
    let (a, b) = (&res.a, &res.b);

    // Which snapshot each side is using (only when not the plain "current" view).
    if a.snapshot_label != "current" || b.snapshot_label != "current" {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{}: {}", a.name, a.snapshot_label),
                Style::default().fg(ACCENT_A),
            ),
            Span::raw("   "),
            Span::styled(
                format!("{}: {}", b.name, b.snapshot_label),
                Style::default().fg(ACCENT_B),
            ),
        ]));
    }

    let (distance, low_confidence) = match &res.verdict {
        Verdict::Refused { reason, .. } => {
            lines.push(Line::styled(
                "Matchup not allowed",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ));
            lines.push(Line::raw(reason.clone()));
            return lines;
        }
        Verdict::Allowed {
            prob_a,
            prob_b,
            low_confidence,
            distance,
            ..
        } => {
            lines.push(Line::from(vec![
                Span::styled(format!("{}: ", a.name), Style::default().fg(ACCENT_A)),
                Span::styled(pct(*prob_a), Style::default().add_modifier(Modifier::BOLD)),
                Span::raw("    "),
                Span::styled(format!("{}: ", b.name), Style::default().fg(ACCENT_B)),
                Span::styled(pct(*prob_b), Style::default().add_modifier(Modifier::BOLD)),
            ]));
            (*distance, *low_confidence)
        }
    };
    if low_confidence {
        lines.push(Line::styled(
            "⚠ Low confidence prediction: one fighter has no known weight class, \
             so treat this as a rough lean.",
            Style::default().fg(Color::Yellow),
        ));
    }
    let dim = Style::default().fg(Color::DarkGray);
    let mut meta = vec![
        Span::styled(format!("model: {}  ", res.model), dim),
        Span::styled(
            format!("test acc: {:.1}%  ", res.test_accuracy * 100.0),
            dim,
        ),
    ];
    if let Some(d) = distance {
        meta.push(Span::styled(format!("division distance: {d}"), dim));
    }
    lines.push(Line::from(meta));
    lines
}

fn render_info(frame: &mut Frame, area: Rect, lines: Vec<Line<'static>>) {
    let info = Paragraph::new(lines)
        .block(titled_block("Win probability"))
        .wrap(Wrap { trim: true });
    frame.render_widget(info, area);
}

/// Gauge for P(A wins). `warn` appends a low-confidence marker to the label for
/// when the "Win probability" box (which normally carries the warning) is hidden.
fn render_gauge(frame: &mut Frame, area: Rect, odds: &Odds<'_>, warn: bool) {
    let mut label = format!(
        "{}  {} | {}  {}",
        odds.a,
        pct(odds.prob_a),
        pct(odds.prob_b),
        odds.b
    );
    if warn {
        label.push_str("  ⚠ low confidence");
    }
    let gauge = Gauge::default()
        .gauge_style(Style::default().fg(ACCENT_A).bg(ACCENT_B))
        .ratio(odds.prob_a.clamp(0.0, 1.0))
        .label(label);
    frame.render_widget(gauge, area);
}

/// The method labels in display order, paired with their probabilities.
fn method_rows(mp: &MethodProbabilities) -> [(&'static str, f64); 3] {
    [
        ("decision", mp.decision),
        ("KO/TKO", mp.ko_tko),
        ("submission", mp.submission),
    ]
}

/// Index of the largest finite value, i.e. a fighter's most likely way to win.
fn best_index(values: &[f64]) -> Option<usize> {
    values
        .iter()
        .enumerate()
        .filter(|(_, p)| p.is_finite())
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i)
}

/// A horizontal share bar `width` cells wide, filled in proportion to `share`.
fn share_bar(share: f64, width: usize) -> (String, String) {
    let ratio = if share.is_finite() {
        share.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let filled = ((ratio * width as f64).round() as usize).min(width);
    ("█".repeat(filled), "░".repeat(width - filled))
}

/// One fighter's "If X wins · 62%" card: how they win as a share of THEIR wins
/// (the three rows sum to 100%), their most likely path highlighted, and that
/// path's joint probability across every outcome of the fight.
fn render_win_card(
    frame: &mut Frame,
    area: Rect,
    name: &str,
    prob_win: f64,
    given: &MethodProbabilities,
    joint: &MethodProbabilities,
    accent: Color,
) {
    let rows = method_rows(given);
    let best = best_index(&rows.map(|(_, p)| p));
    // "submission" (10) + gap + bar + gap + "100%" (4).
    let bar_w = (area.width.saturating_sub(2) as usize).saturating_sub(16);

    let mut lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .map(|(i, (label, share))| {
            let label_style = if Some(i) == best {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Gray)
            };
            let (filled, empty) = share_bar(*share, bar_w);
            let mut spans = vec![Span::styled(format!("{label:<10} "), label_style)];
            if bar_w > 0 {
                spans.push(Span::styled(filled, Style::default().fg(accent)));
                spans.push(Span::styled(empty, Style::default().fg(Color::DarkGray)));
                spans.push(Span::raw(" "));
            }
            spans.push(Span::styled(format!("{:>4}", pct(*share)), label_style));
            Line::from(spans)
        })
        .collect();

    if let Some(i) = best {
        let (label, _) = rows[i];
        let overall = method_rows(joint)[i].1;
        lines.push(Line::from(vec![
            Span::styled("Best path: ", Style::default().fg(Color::Gray)),
            Span::styled(
                label,
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" · {} overall", pct(overall)),
                Style::default().fg(Color::Gray),
            ),
        ]));
    }

    let title = format!("If {name} wins · {}", pct(prob_win));
    let card =
        Paragraph::new(lines).block(titled_block(&title).border_style(Style::default().fg(accent)));
    frame.render_widget(card, area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_rows_has_room_for_everything_when_tall() {
        // 25 rows: info (2 lines + borders), a 3-row gauge, the 6-row method
        // cards, and the whole 12-row tale.
        assert_eq!(
            result_rows(25, 2, WIN_CARD_ROWS),
            ResultRows {
                info: 4,
                gauge: 3,
                method: 6
            }
        );
    }

    #[test]
    fn result_rows_keep_the_whole_tale_before_a_taller_gauge() {
        // 23 rows (a 140x45 terminal): a 3-row gauge would cut the tale to 10
        // rows, so the gauge stays at one row and the tale gets all 12.
        let rows = result_rows(23, 2, WIN_CARD_ROWS);
        assert_eq!(rows.gauge, 1);
        assert_eq!(23 - rows.info - rows.gauge - rows.method, TALE_ROWS);
    }

    #[test]
    fn result_rows_keeps_method_cards_and_gauge_when_short() {
        // 8 rows (an 80x30 terminal): the cards and a 1-row gauge win; the info
        // box is dropped whole rather than clipped to an empty border.
        assert_eq!(
            result_rows(8, 2, WIN_CARD_ROWS),
            ResultRows {
                info: 0,
                gauge: 1,
                method: 6
            }
        );
        // One more row is still not enough for the info box; it upgrades nothing.
        assert_eq!(result_rows(9, 2, WIN_CARD_ROWS).info, 0);
        // Enough for the info box -> it comes back before the taller gauge.
        assert_eq!(
            result_rows(11, 2, WIN_CARD_ROWS),
            ResultRows {
                info: 4,
                gauge: 1,
                method: 6
            }
        );
    }

    #[test]
    fn result_rows_never_exceeds_the_area() {
        for h in 0..30 {
            let r = result_rows(h, 3, WIN_CARD_ROWS);
            assert!(r.info + r.gauge + r.method <= h, "{h}: {r:?}");
        }
        // No method block -> nothing reserved for it.
        assert_eq!(result_rows(20, 2, 0).method, 0);
    }

    #[test]
    fn best_index_picks_the_largest_finite_share() {
        assert_eq!(best_index(&[0.2, 0.5, 0.3]), Some(1));
        assert_eq!(best_index(&[f64::NAN, f64::NAN, 0.1]), Some(2));
        assert_eq!(best_index(&[f64::NAN; 3]), None);
    }

    #[test]
    fn share_bar_fills_in_proportion() {
        assert_eq!(share_bar(0.5, 10), ("█".repeat(5), "░".repeat(5)));
        assert_eq!(share_bar(1.0, 4), ("█".repeat(4), String::new()));
        assert_eq!(share_bar(f64::NAN, 3), (String::new(), "░".repeat(3)));
        assert_eq!(share_bar(f64::NAN, 0), (String::new(), String::new()));
    }
}
