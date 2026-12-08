//! The live worker panel shown in the loading overlay during a scrape: one
//! cell per worker slot with what it is fetching and for how long, under a
//! title carrying the busy count and the current stage's progress, or how the
//! run ended.

use std::time::Instant;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::titled_block;
use crate::jobs::JobStatus;
use crate::scrape_monitor::{ScrapeMonitor, Summary, WorkerSlot};

/// Columns one worker cell needs to read well.
const CELL_WIDTH: u16 = 38;
/// Room for "#00 ● " before the job name.
const PREFIX_WIDTH: usize = 6;
/// Room for the job name column.
const JOB_WIDTH: usize = 8;
/// Room for the elapsed time column (" 12.3s").
const ELAPSED_WIDTH: usize = 7;

/// Rows the panel needs (borders included) to show every worker in `width`
/// columns, capped at `max_height`.
pub fn panel_height(monitor: &ScrapeMonitor, width: u16, max_height: u16) -> u16 {
    let (_, rows) = grid_shape(monitor.workers.len(), width.saturating_sub(2));
    (rows as u16 + 2).min(max_height)
}

/// Draws the panel for `monitor` into `area`.
pub fn render(
    frame: &mut Frame,
    area: Rect,
    monitor: &ScrapeMonitor,
    status: JobStatus,
    now: Instant,
) {
    let inner_width = area.width.saturating_sub(2);
    let (cols, rows) = grid_shape(monitor.workers.len(), inner_width);
    let cell_width = usize::from(inner_width) / cols.max(1);
    let visible_rows = usize::from(area.height.saturating_sub(2)).min(rows);

    let lines: Vec<Line> = (0..visible_rows)
        .map(|row| {
            let spans: Vec<Span> = (0..cols)
                .filter_map(|col| {
                    // Fill down each column first, so ids read top to bottom.
                    let index = col * rows + row;
                    monitor
                        .workers
                        .get(index)
                        .map(|slot| worker_cell(index, slot, now, cell_width))
                })
                .flatten()
                .collect();
            Line::from(spans)
        })
        .collect();
    frame.render_widget(
        Paragraph::new(lines).block(titled_block(&panel_title(monitor, status))),
        area,
    );
}

/// `(columns, rows)` to lay out `workers` cells in `width` columns.
fn grid_shape(workers: usize, width: u16) -> (usize, usize) {
    let cols = usize::from((width / CELL_WIDTH).max(1)).min(workers.max(1));
    (cols, workers.div_ceil(cols))
}

/// The panel title: busy workers and stage progress while running, then how
/// the job ended and its tally.
fn panel_title(monitor: &ScrapeMonitor, status: JobStatus) -> String {
    let (head, outcome) = match status {
        JobStatus::Running => (
            format!("Workers {}/{} busy", monitor.busy(), monitor.workers.len()),
            None,
        ),
        JobStatus::Done => ("Workers · finished".to_string(), monitor.summary),
        JobStatus::Failed => ("Workers · stopped".to_string(), monitor.summary),
    };
    if let Some(summary) = outcome {
        return format!("{head}: {}", tally(summary));
    }
    let mut title = head;
    if let Some(stage) = &monitor.stage {
        match stage.fraction() {
            Some((done, total)) => title.push_str(&format!(" · {} {done}/{total}", stage.name)),
            None => title.push_str(&format!(" · {} {} done", stage.name, stage.done)),
        }
        if stage.failed > 0 {
            title.push_str(&format!(" · {} failed", stage.failed));
        }
    }
    title
}

/// The run's final counts in words.
fn tally(s: Summary) -> String {
    let plural = |n: u64| if n == 1 { "" } else { "s" };
    format!(
        "{} new fighter{}, {} refreshed, {} new event{}, {} failed",
        s.fighters_new,
        plural(s.fighters_new),
        s.fighters_refreshed,
        s.events_new,
        plural(s.events_new),
        s.fighters_failed + s.events_failed
    )
}

/// One worker cell, padded to `width` columns.
fn worker_cell(index: usize, slot: &WorkerSlot, now: Instant, width: usize) -> Vec<Span<'static>> {
    let id = format!("#{index:02} ");
    let Some(task) = &slot.task else {
        let rest = width.saturating_sub(id.chars().count());
        return vec![Span::styled(
            format!("{id}{:<rest$}", "○ idle"),
            Style::default().fg(Color::DarkGray),
        )];
    };
    let colour = job_colour(&task.job);
    let elapsed = format!(
        "{:>w$}",
        format!(
            "{:.1}s",
            now.saturating_duration_since(task.since).as_secs_f64()
        ),
        w = ELAPSED_WIDTH - 1
    );
    let label_width = width.saturating_sub(PREFIX_WIDTH + JOB_WIDTH + ELAPSED_WIDTH);
    vec![
        Span::styled(id, Style::default().fg(Color::Gray)),
        Span::styled("● ", Style::default().fg(colour)),
        Span::styled(
            format!("{:<JOB_WIDTH$}", task.job),
            Style::default().fg(colour).add_modifier(Modifier::BOLD),
        ),
        Span::raw(fit(&task.label, label_width)),
        Span::styled(format!("{elapsed} "), Style::default().fg(Color::DarkGray)),
    ]
}

/// Each job kind gets its own colour so the mix of work is visible at a glance.
fn job_colour(job: &str) -> Color {
    match job {
        "index" => Color::Blue,
        "fighter" => Color::Cyan,
        "event" => Color::Magenta,
        "fight" => Color::Yellow,
        _ => Color::White,
    }
}

/// `text` padded or cut (with an ellipsis) to exactly `width` columns.
fn fit(text: &str, width: usize) -> String {
    let len = text.chars().count();
    if len <= width {
        format!("{text:<width$}")
    } else if width == 0 {
        String::new()
    } else {
        let mut cut: String = text.chars().take(width - 1).collect();
        cut.push('…');
        cut
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::scrape_monitor::{ProgressEvent, parse_event};

    fn monitor(lines: &[&str]) -> ScrapeMonitor {
        let mut m = ScrapeMonitor::default();
        for line in lines {
            m.apply(parse_event(line).expect("a progress event"), Instant::now());
        }
        m
    }

    fn text(spans: &[Span]) -> String {
        spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn grid_fills_columns_that_fit_the_width() {
        assert_eq!(grid_shape(16, 80), (2, 8));
        assert_eq!(grid_shape(16, 160), (4, 4));
        assert_eq!(
            grid_shape(16, 20),
            (1, 16),
            "a narrow panel still shows one column"
        );
        assert_eq!(
            grid_shape(2, 200),
            (2, 1),
            "never more columns than workers"
        );
    }

    #[test]
    fn title_shows_busy_workers_and_stage_progress() {
        let m = monitor(&[
            r#"{"type":"start","workers":4,"mode":"incremental"}"#,
            r#"{"type":"worker","worker":2,"state":"busy","job":"fighter","label":"Jon Jones"}"#,
            r#"{"type":"count","stage":"fighters","done":12,"failed":1,"total":340}"#,
        ]);
        assert_eq!(
            panel_title(&m, JobStatus::Running),
            "Workers 1/4 busy · fighters 12/340 · 1 failed"
        );
        let unknown = monitor(&[
            r#"{"type":"start","workers":2,"mode":"incremental"}"#,
            r#"{"type":"count","stage":"events","done":3,"failed":0,"total":0}"#,
        ]);
        assert_eq!(
            panel_title(&unknown, JobStatus::Running),
            "Workers 0/2 busy · events 3 done"
        );
    }

    #[test]
    fn title_reports_the_result_by_how_the_job_ended() {
        let m = monitor(&[
            r#"{"type":"start","workers":1,"mode":"incremental"}"#,
            r#"{"type":"finish","fighters_new":2,"fighters_refreshed":5,"fighters_skipped":0,"fighters_failed":1,"events_new":1,"events_skipped":1,"events_failed":0,"elapsed_ms":9}"#,
        ]);
        assert_eq!(
            panel_title(&m, JobStatus::Done),
            "Workers · finished: 2 new fighters, 5 refreshed, 1 new event, 1 failed"
        );
        assert_eq!(
            panel_title(&m, JobStatus::Failed),
            "Workers · stopped: 2 new fighters, 5 refreshed, 1 new event, 1 failed"
        );
        let one = monitor(&[
            r#"{"type":"finish","fighters_new":1,"fighters_refreshed":0,"fighters_skipped":0,"fighters_failed":0,"events_new":0,"events_skipped":0,"events_failed":0,"elapsed_ms":9}"#,
        ]);
        assert_eq!(
            panel_title(&one, JobStatus::Done),
            "Workers · finished: 1 new fighter, 0 refreshed, 0 new events, 0 failed"
        );
    }

    #[test]
    fn title_says_stopped_when_the_scraper_dies_without_a_tally() {
        let m = monitor(&[
            r#"{"type":"start","workers":2,"mode":"full"}"#,
            r#"{"type":"count","stage":"fighters","done":3,"failed":0,"total":8}"#,
        ]);
        assert_eq!(
            panel_title(&m, JobStatus::Failed),
            "Workers · stopped · fighters 3/8"
        );
    }

    #[test]
    fn busy_cells_show_job_label_and_elapsed_time_at_a_fixed_width() {
        let mut m = ScrapeMonitor::default();
        let start = Instant::now();
        m.apply(
            ProgressEvent::Start {
                workers: 1,
                mode: "full".into(),
            },
            start,
        );
        m.apply(
            parse_event(r#"{"type":"worker","worker":0,"state":"busy","job":"fight","label":"UFC 300: Pereira vs Hill · bout 3/13"}"#)
                .unwrap(),
            start,
        );
        let cell = worker_cell(0, &m.workers[0], start + Duration::from_millis(1250), 38);
        let line = text(&cell);
        assert_eq!(line.chars().count(), 38, "{line:?}");
        assert!(line.starts_with("#00 ● fight   UFC 300"), "{line:?}");
        assert!(line.contains('…'), "a long label is cut: {line:?}");
        assert!(line.trim_end().ends_with("1.2s"), "{line:?}");
    }

    #[test]
    fn idle_cells_are_padded_to_the_cell_width() {
        let line = text(&worker_cell(7, &WorkerSlot::default(), Instant::now(), 20));
        assert_eq!(line, format!("{:<20}", "#07 ○ idle"));
    }

    #[test]
    fn fit_pads_or_cuts_to_the_width() {
        assert_eq!(fit("abc", 5), "abc  ");
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("abc", 0), "");
    }
}
