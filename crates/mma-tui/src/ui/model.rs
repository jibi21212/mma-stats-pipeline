//! Model screen: the predictor's load state, the headline metrics, the full
//! per-model hold-out table, and the train / reload actions.
//!
//! Training output streams in the loading overlay (`ui::loading`), not here.
//! On completion `app::on_job_complete` reloads the engine, so the new metrics
//! show up the moment the user dismisses the finished log and lands back here.
//!
//! Reads `app.engine` (load state and the saved [`TrainingReport`]). Key
//! handling (^T/Enter train, ^L reload) lives in `app`; this file only renders.

use chrono::Local;
use mma_ml::training::TrainingReport;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, Wrap};

use super::titled_block;
use crate::app::App;
use crate::engine::EngineStatus;

/// Placeholder for a value that does not apply.
const NONE: &str = "-";

/// Render the Model screen: a left status/actions column and a right metrics
/// column (headline numbers + the per-model hold-out table).
pub fn render(frame: &mut Frame, area: Rect, app: &App) {
    let [status_area, metrics_area] =
        Layout::horizontal([Constraint::Percentage(42), Constraint::Percentage(58)]).areas(area);
    render_status(frame, status_area, app);
    let report = app.engine.predictor().map(|p| &p.artifact().report);
    render_metrics(frame, metrics_area, report);
}

// --------------------------------------------------------------------------- //
// LEFT: status + actions
// --------------------------------------------------------------------------- //

fn render_status(frame: &mut Frame, area: Rect, app: &App) {
    let mut lines = status_banner(app.engine.status());
    lines.push(Line::raw(""));

    if let Some(predictor) = app.engine.predictor() {
        let artifact = predictor.artifact();
        let best = artifact.report.best_scores();
        lines.push(kv("Roster size", &format!("{} fighters", app.roster.len())));
        lines.push(kv("Test accuracy", &fmt_pct(best.accuracy)));
        lines.push(kv("Best model", &artifact.report.best.to_string()));
        let trained = artifact.trained_at.with_timezone(&Local);
        lines.push(kv("Trained", &trained.format("%Y-%m-%d %H:%M").to_string()));
    }

    lines.push(Line::raw(""));
    lines.push(Line::styled("Model file", Style::default().fg(Color::Gray)));
    let path = app.engine.model_path();
    let shown = path.strip_prefix(&app.config.repo_root).unwrap_or(path);
    lines.push(Line::styled(
        shown.display().to_string(),
        Style::default().fg(Color::White),
    ));

    lines.push(Line::raw(""));
    lines.push(Line::styled(
        "Actions",
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    ));
    lines.push(action("^T / ⏎", "train the model (streams in the overlay)"));
    lines.push(action("^L", "reload the model and fight history from disk"));

    let p = Paragraph::new(lines)
        .block(titled_block("Model status"))
        .wrap(Wrap { trim: true });
    frame.render_widget(p, area);
}

/// The big, unmissable load-state banner (one or two lines).
fn status_banner(status: EngineStatus<'_>) -> Vec<Line<'static>> {
    let banner = |text: &str, colour: Color| {
        Line::styled(
            text.to_string(),
            Style::default().fg(colour).add_modifier(Modifier::BOLD),
        )
    };
    match status {
        EngineStatus::Loading => vec![banner("◌ LOADING MODEL...", Color::Yellow)],
        EngineStatus::Ready { reloading: false } => vec![banner("● MODEL READY", Color::Green)],
        EngineStatus::Ready { reloading: true } => {
            vec![banner("● MODEL READY (reloading...)", Color::Green)]
        }
        EngineStatus::Missing => vec![banner("○ NO MODEL - train one", Color::Yellow)],
        EngineStatus::Failed(message) => vec![
            banner("✕ MODEL UNUSABLE - retrain to replace it", Color::Red),
            Line::styled(message.to_string(), Style::default().fg(Color::Gray)),
        ],
    }
}

// --------------------------------------------------------------------------- //
// RIGHT: metrics (headline summary + per-model table)
// --------------------------------------------------------------------------- //

fn render_metrics(frame: &mut Frame, area: Rect, report: Option<&TrainingReport>) {
    let Some(report) = report else {
        let dim = Style::default().fg(Color::DarkGray);
        let p = Paragraph::new(vec![
            Line::styled("No metrics yet.", dim.add_modifier(Modifier::BOLD)),
            Line::raw(""),
            Line::styled(
                "Press ^T (or Enter) to train the model. Metrics appear here once",
                dim,
            ),
            Line::styled("training finishes and the model reloads.", dim),
        ])
        .block(titled_block("Metrics"))
        .wrap(Wrap { trim: true });
        frame.render_widget(p, area);
        return;
    };

    let summary = summary_rows(report);
    let [summary_area, table_area] = Layout::vertical([
        Constraint::Length(summary.len() as u16 + 2),
        Constraint::Min(0),
    ])
    .areas(area);
    let lines: Vec<Line> = summary
        .into_iter()
        .map(|(label, value)| metric_kv(label, value))
        .collect();
    let p = Paragraph::new(lines)
        .block(titled_block("Metrics"))
        .wrap(Wrap { trim: true });
    frame.render_widget(p, summary_area);
    render_model_table(frame, table_area, report);
}

/// Render every candidate's hold-out scores, starring the chosen one, with
/// the model-free baselines below.
fn render_model_table(frame: &mut Frame, area: Rect, report: &TrainingReport) {
    let header = Row::new(["model", "accuracy", "log-loss", "brier"].map(Cell::from)).style(
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    );
    let rows: Vec<Row> = model_rows(report)
        .into_iter()
        .map(|r| {
            let style = if r.is_best {
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD)
            } else if r.is_baseline {
                Style::default().fg(Color::DarkGray)
            } else {
                Style::default()
            };
            Row::new([r.name, r.accuracy, r.log_loss, r.brier].map(Cell::from)).style(style)
        })
        .collect();
    let widths = [
        Constraint::Percentage(40),
        Constraint::Percentage(20),
        Constraint::Percentage(20),
        Constraint::Percentage(20),
    ];
    let table = Table::new(rows, widths)
        .header(header)
        .block(titled_block("Per-model hold-out (★ = best)"));
    frame.render_widget(table, area);
}

// --------------------------------------------------------------------------- //
// PURE helpers (formatting; unit-tested below).
// --------------------------------------------------------------------------- //

/// The headline numbers of a training run, as `(label, value)` pairs.
fn summary_rows(report: &TrainingReport) -> Vec<(&'static str, String)> {
    let best = report.best_scores();
    let mut rows = vec![
        ("Test accuracy", fmt_pct(best.accuracy)),
        ("Test log-loss", fmt_num(best.log_loss)),
        ("Test brier", fmt_num(best.brier)),
        ("Best model", report.best.to_string()),
        ("Test cutoff", report.test_cutoff.to_string()),
        ("Train rows", report.n_train.to_string()),
        ("Test rows", report.n_test.to_string()),
    ];
    if let (Some(model), Some(base)) = (report.method.log_loss, report.method.baseline_log_loss) {
        rows.push((
            "Method log-loss",
            format!("{} (base rate {})", fmt_num(model), fmt_num(base)),
        ));
    }
    if report.suggests_leakage() {
        rows.push((
            "Warning",
            "accuracy above 70% suggests temporal leakage".to_string(),
        ));
    }
    rows
}

/// One assembled row of the per-model table.
#[derive(Debug, Clone, PartialEq)]
struct ModelRow {
    name: String,
    accuracy: String,
    log_loss: String,
    brier: String,
    is_best: bool,
    is_baseline: bool,
}

/// Every candidate (the best one starred), then the accuracy-only baselines.
fn model_rows(report: &TrainingReport) -> Vec<ModelRow> {
    let candidates = report.candidates.iter().map(|c| {
        let is_best = c.kind == report.best;
        ModelRow {
            name: if is_best {
                format!("{} ★", c.kind)
            } else {
                c.kind.to_string()
            },
            accuracy: fmt_num(c.scores.accuracy),
            log_loss: fmt_num(c.scores.log_loss),
            brier: fmt_num(c.scores.brier),
            is_best,
            is_baseline: false,
        }
    });
    let b = report.baselines;
    let baselines = [
        ("higher Elo", b.higher_elo),
        ("more experienced", b.more_experienced),
        ("base rate", b.base_rate),
    ]
    .into_iter()
    .map(|(name, accuracy)| ModelRow {
        name: format!("baseline: {name}"),
        accuracy: fmt_num(accuracy),
        log_loss: NONE.to_string(),
        brier: NONE.to_string(),
        is_best: false,
        is_baseline: true,
    });
    candidates.chain(baselines).collect()
}

fn metric_kv(label: &str, value: String) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<22}"), Style::default().fg(Color::Gray)),
        Span::styled(value, Style::default().add_modifier(Modifier::BOLD)),
    ])
}

/// Format a 0..1 fraction as a percentage, e.g. `0.624 -> "62.4%"`.
fn fmt_pct(v: f64) -> String {
    if v.is_finite() {
        format!("{:.1}%", v * 100.0)
    } else {
        NONE.to_string()
    }
}

/// Format a score to four decimals.
fn fmt_num(v: f64) -> String {
    if v.is_finite() {
        format!("{v:.4}")
    } else {
        NONE.to_string()
    }
}

fn kv(key: &str, val: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{key:<14}"), Style::default().fg(Color::Gray)),
        Span::styled(
            val.to_string(),
            Style::default().add_modifier(Modifier::BOLD),
        ),
    ])
}

fn action(key: &str, desc: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            format!("  {key:<8}"),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(desc.to_string(), Style::default().fg(Color::Gray)),
    ])
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use mma_ml::evaluation::{Baselines, Scores};
    use mma_ml::method::MethodGrade;
    use mma_ml::model::ModelKind;
    use mma_ml::training::CandidateScores;

    use super::*;

    fn report(best_accuracy: f64) -> TrainingReport {
        TrainingReport {
            test_cutoff: NaiveDate::from_ymd_opt(2023, 1, 1).unwrap(),
            n_train: 1200,
            n_test: 300,
            candidates: vec![
                CandidateScores {
                    kind: ModelKind::Logistic,
                    scores: Scores {
                        accuracy: 0.60,
                        log_loss: 0.66,
                        brier: 0.24,
                    },
                },
                CandidateScores {
                    kind: ModelKind::GradientBoosting,
                    scores: Scores {
                        accuracy: best_accuracy,
                        log_loss: 0.64,
                        brier: 0.23,
                    },
                },
            ],
            best: ModelKind::GradientBoosting,
            baselines: Baselines {
                higher_elo: 0.58,
                more_experienced: 0.45,
                base_rate: 0.5,
            },
            method: MethodGrade {
                n_test: 150,
                log_loss: Some(0.95),
                baseline_log_loss: Some(1.02),
            },
        }
    }

    #[test]
    fn formats_percentages_and_scores() {
        assert_eq!(fmt_pct(0.624), "62.4%");
        assert_eq!(fmt_pct(f64::NAN), NONE);
        assert_eq!(fmt_num(0.51234), "0.5123");
        assert_eq!(fmt_num(f64::INFINITY), NONE);
    }

    #[test]
    fn summary_leads_with_the_best_models_scores() {
        let rows = summary_rows(&report(0.63));
        assert_eq!(rows[0], ("Test accuracy", "63.0%".to_string()));
        assert_eq!(rows[1], ("Test log-loss", "0.6400".to_string()));
        assert!(rows.contains(&("Train rows", "1200".to_string())));
        assert!(rows.contains(&("Method log-loss", "0.9500 (base rate 1.0200)".to_string())));
        assert!(!rows.iter().any(|(label, _)| *label == "Warning"));
    }

    #[test]
    fn summary_warns_about_suspicious_accuracy() {
        let rows = summary_rows(&report(0.75));
        assert!(rows.iter().any(|(label, _)| *label == "Warning"));
    }

    #[test]
    fn model_rows_star_the_best_then_list_baselines() {
        let rows = model_rows(&report(0.63));
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].name, "logistic");
        assert!(!rows[0].is_best);
        assert_eq!(rows[1].name, "gradient_boosting ★");
        assert!(rows[1].is_best);
        assert_eq!(rows[1].accuracy, "0.6300");
        let elo = &rows[2];
        assert_eq!(elo.name, "baseline: higher Elo");
        assert_eq!(
            (elo.accuracy.as_str(), elo.log_loss.as_str()),
            ("0.5800", NONE)
        );
        assert!(rows[2..].iter().all(|r| r.is_baseline));
    }
}
