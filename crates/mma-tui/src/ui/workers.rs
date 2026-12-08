//! The live worker panel shown in the loading overlay during a scrape: one
//! cell per worker slot with what it is fetching and for how long, under a
//! title carrying the busy count and the current stage's progress, or how the
//! run ended. A panel too short for every full cell drops the job column, and
//! one still too short lists busy workers first and counts the rest.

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
/// Columns a cell without the job column needs; colour still shows the job.
const COMPACT_CELL_WIDTH: u16 = 26;
/// Room for "#00 ● " before the job name.
const PREFIX_WIDTH: usize = 6;
/// Room for the job name column.
const JOB_WIDTH: usize = 8;
/// Room for the elapsed time column (" 12.3s").
const ELAPSED_WIDTH: usize = 7;

/// Rows the panel needs (borders included) in `width` columns, capped at
/// `max_height` but never less than one row of cells.
pub fn panel_height(monitor: &ScrapeMonitor, width: u16, max_height: u16) -> u16 {
    let max_height = max_height.max(3);
    let grid = Grid::fit(
        monitor.workers.len(),
        width.saturating_sub(2),
        usize::from(max_height - 2),
    );
    (grid.rows as u16 + 2).min(max_height)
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
    let workers = monitor.workers.len();
    let grid = Grid::fit(
        workers,
        inner_width,
        usize::from(area.height.saturating_sub(2)),
    );
    let cell_width = usize::from(inner_width) / grid.cols;

    let mut order: Vec<usize> = (0..workers).collect();
    let capacity = grid.cols * grid.rows;
    let mut marker = None;
    if workers > capacity {
        order.sort_by_key(|&i| monitor.workers[i].task.is_none());
        let hidden = order.split_off(capacity.saturating_sub(1));
        let busy = hidden
            .iter()
            .filter(|&&i| monitor.workers[i].task.is_some())
            .count();
        marker = Some(format!("+{} more ({busy} busy)", hidden.len()));
    }
    let mut cells: Vec<Vec<Span>> = order
        .into_iter()
        .map(|i| worker_cell(i, &monitor.workers[i], now, cell_width, grid.compact))
        .collect();
    cells.extend(marker.map(|text| vec![Span::raw(fit(&text, cell_width))]));

    let lines: Vec<Line> = (0..grid.rows)
        .map(|row| {
            // Fill down each column first, so ids read top to bottom.
            let spans: Vec<Span> = (0..grid.cols)
                .filter_map(|col| cells.get(col * grid.rows + row))
                .flatten()
                .cloned()
                .collect();
            Line::from(spans)
        })
        .collect();
    frame.render_widget(
        Paragraph::new(lines).block(titled_block(&panel_title(monitor, status))),
        area,
    );
}

/// How the cells are laid out.
#[derive(Debug, PartialEq, Eq)]
struct Grid {
    cols: usize,
    rows: usize,
    compact: bool,
}

impl Grid {
    /// Full cells if every worker fits in `max_rows`, else compact ones, with
    /// the rows cut to `max_rows`.
    fn fit(workers: usize, width: u16, max_rows: usize) -> Grid {
        let (cols, rows) = grid_shape(workers, width, CELL_WIDTH);
        if rows <= max_rows {
            return Grid {
                cols,
                rows,
                compact: false,
            };
        }
        let (cols, rows) = grid_shape(workers, width, COMPACT_CELL_WIDTH);
        Grid {
            cols,
            rows: rows.min(max_rows),
            compact: true,
        }
    }
}

/// `(columns, rows)` to lay out `workers` cells of `cell_width` in `width`
/// columns.
fn grid_shape(workers: usize, width: u16, cell_width: u16) -> (usize, usize) {
    let cols = usize::from((width / cell_width).max(1)).min(workers.max(1));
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
        if stage.rejected > 0 {
            title.push_str(&format!(" · {} rejected", stage.rejected));
        }
    }
    title
}

/// The run's final counts in words. Events a full run replaced and events
/// rejected are only mentioned when there are some, so the usual incremental
/// line stays short.
fn tally(s: Summary) -> String {
    let plural = |n: u64| if n == 1 { "" } else { "s" };
    let mut events = format!("{} new event{}", s.events_new, plural(s.events_new));
    if s.events_refreshed > 0 {
        let n = s.events_refreshed;
        events.push_str(&format!(", {n} event{} refreshed", plural(n)));
    }
    if s.events_rejected > 0 {
        events.push_str(&format!(", {} rejected", s.events_rejected));
    }
    format!(
        "{} new fighter{}, {} refreshed, {events}, {} failed",
        s.fighters_new,
        plural(s.fighters_new),
        s.fighters_refreshed,
        s.fighters_failed + s.events_failed
    )
}

/// One worker cell, padded to `width` columns.
fn worker_cell(
    index: usize,
    slot: &WorkerSlot,
    now: Instant,
    width: usize,
    compact: bool,
) -> Vec<Span<'static>> {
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
    let job_width = if compact { 0 } else { JOB_WIDTH };
    let label_width = width.saturating_sub(PREFIX_WIDTH + job_width + ELAPSED_WIDTH);
    vec![
        Span::styled(id, Style::default().fg(Color::Gray)),
        Span::styled("● ", Style::default().fg(colour)),
        Span::styled(
            fit(&task.job, job_width),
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

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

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
        assert_eq!(grid_shape(16, 80, CELL_WIDTH), (2, 8));
        assert_eq!(grid_shape(16, 160, CELL_WIDTH), (4, 4));
        assert_eq!(
            grid_shape(16, 20, CELL_WIDTH),
            (1, 16),
            "a narrow panel still shows one column"
        );
        assert_eq!(
            grid_shape(2, 200, CELL_WIDTH),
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
    fn rejected_events_are_reported_apart_from_failures() {
        let mut running = monitor(&[
            r#"{"type":"start","workers":2,"mode":"incremental"}"#,
            r#"{"type":"stage","stage":"events","total":0}"#,
            r#"{"type":"count","stage":"events","done":5,"failed":1,"rejected":2,"total":0}"#,
        ]);
        assert_eq!(
            panel_title(&running, JobStatus::Running),
            "Workers 0/2 busy · events 5 done · 1 failed · 2 rejected"
        );
        running.apply(
            parse_event(r#"{"type":"finish","fighters_new":0,"fighters_refreshed":0,"fighters_skipped":0,"fighters_failed":0,"events_new":3,"events_refreshed":0,"events_rejected":2,"events_skipped":1,"events_failed":0,"elapsed_ms":9}"#).unwrap(),
            Instant::now(),
        );
        assert_eq!(
            panel_title(&running, JobStatus::Done),
            "Workers · finished: 0 new fighters, 0 refreshed, 3 new events, 2 rejected, 0 failed"
        );
    }

    #[test]
    fn title_counts_the_events_a_full_run_replaced() {
        let m = monitor(&[
            r#"{"type":"start","workers":16,"mode":"full"}"#,
            r#"{"type":"finish","fighters_new":3,"fighters_refreshed":4640,"fighters_skipped":0,"fighters_failed":0,"events_new":2,"events_refreshed":801,"events_skipped":0,"events_failed":1,"elapsed_ms":9}"#,
        ]);
        assert_eq!(
            panel_title(&m, JobStatus::Done),
            "Workers · finished: 3 new fighters, 4640 refreshed, 2 new events, 801 events refreshed, 1 failed"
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
        let cell = worker_cell(
            0,
            &m.workers[0],
            start + Duration::from_millis(1250),
            38,
            false,
        );
        let line = text(&cell);
        assert_eq!(line.chars().count(), 38, "{line:?}");
        assert!(line.starts_with("#00 ● fight   UFC 300"), "{line:?}");
        assert!(line.contains('…'), "a long label is cut: {line:?}");
        assert!(line.trim_end().ends_with("1.2s"), "{line:?}");
    }

    #[test]
    fn idle_cells_are_padded_to_the_cell_width() {
        let line = text(&worker_cell(
            7,
            &WorkerSlot::default(),
            Instant::now(),
            20,
            false,
        ));
        assert_eq!(line, format!("{:<20}", "#07 ○ idle"));
    }

    /// The panel as the overlay draws it in a body `width` by 19 rows (an
    /// 80x24 terminal's body height), one string per row.
    fn screen(m: &ScrapeMonitor, width: u16) -> Vec<String> {
        let height = panel_height(m, width, 19 / 2);
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|f| render(f, f.area(), m, JobStatus::Running, Instant::now()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    fn sixteen_workers(busy: std::ops::Range<usize>) -> ScrapeMonitor {
        let mut m = monitor(&[r#"{"type":"start","workers":16,"mode":"full"}"#]);
        for worker in busy {
            let line = format!(
                r#"{{"type":"worker","worker":{worker},"state":"busy","job":"fighter","label":"Jon Jones"}}"#
            );
            m.apply(parse_event(&line).unwrap(), Instant::now());
        }
        m
    }

    fn shown(screen: &[String]) -> Vec<usize> {
        let text = screen.join("\n");
        (0..16)
            .filter(|i| text.contains(&format!("#{i:02} ")))
            .collect()
    }

    #[test]
    fn all_sixteen_workers_fit_at_80_columns_in_compact_cells() {
        let rows = screen(&sixteen_workers(0..16), 80);
        assert_eq!(shown(&rows), (0..16).collect::<Vec<_>>());
        assert!(rows[0].contains("Workers 16/16 busy"), "{rows:?}");
        assert!(!rows.join("").contains("fighter"), "{rows:?}");
        assert!(!rows.join("").contains("more"), "{rows:?}");
    }

    #[test]
    fn a_short_panel_lists_busy_workers_first_and_counts_the_rest() {
        let rows = screen(&sixteen_workers(12..16), 60);
        assert_eq!(shown(&rows), [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 13, 14, 15]);
        assert!(rows.join("").contains("+3 more (0 busy)"), "{rows:?}");
        assert!(rows[0].contains("Workers 4/16 busy"), "{rows:?}");

        let rows = screen(&sixteen_workers(0..16), 60);
        assert_eq!(shown(&rows).len(), 13);
        assert!(rows.join("").contains("+3 more (3 busy)"), "{rows:?}");
    }

    #[test]
    fn fit_pads_or_cuts_to_the_width() {
        assert_eq!(fit("abc", 5), "abc  ");
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("abc", 0), "");
    }
}
