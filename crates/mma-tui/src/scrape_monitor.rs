//! The live view of a running scrape: what each worker is doing and how far
//! each stage has got.
//!
//! The Go scraper, run with `--progress=json`, writes one JSON event per line
//! on stdout (see `scraper-go/internal/progress`). [`parse_event`] recognises
//! those lines and [`ScrapeMonitor::apply`] folds them into the state the
//! loading overlay draws. Anything that is not a progress event is ordinary log
//! output. The TUI always passes the flag, and at startup it skips a prebuilt
//! binary older than the Go sources.

use std::time::Instant;

use serde::Deserialize;

/// One progress event, exactly as the scraper writes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProgressEvent {
    /// The run began with this many worker slots.
    Start { workers: usize, mode: String },
    /// A stage began; `total` is 0 when it is not known up front.
    Stage { stage: String, total: usize },
    /// A worker went busy or idle.
    Worker {
        worker: usize,
        #[serde(flatten)]
        state: WorkerState,
    },
    /// A stage's progress.
    Count {
        stage: String,
        done: u64,
        failed: u64,
        /// Items deliberately not saved (an already-stored event the run may
        /// not replace). Defaults to 0 for scrapers that predate the field.
        #[serde(default)]
        rejected: u64,
        total: usize,
    },
    /// The run's final tally.
    Finish(Summary),
}

/// What a worker event says about its worker.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum WorkerState {
    /// Working on one item, e.g. job "fighter", label "Jon Jones".
    Busy { job: String, label: String },
    /// Free again.
    Idle,
}

/// The run's final tally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Summary {
    pub fighters_new: u64,
    pub fighters_refreshed: u64,
    pub fighters_skipped: u64,
    pub fighters_failed: u64,
    pub events_new: u64,
    /// Stored events a `--full` run fetched again and replaced. Defaults to
    /// 0 so a scraper built before the field existed still parses.
    #[serde(default)]
    pub events_refreshed: u64,
    /// Stored events the run was not allowed to replace (never failures).
    /// Defaults to 0 for scrapers that predate the field.
    #[serde(default)]
    pub events_rejected: u64,
    pub events_skipped: u64,
    pub events_failed: u64,
    pub elapsed_ms: u64,
}

/// The progress event on `line`, if it is one.
pub fn parse_event(line: &str) -> Option<ProgressEvent> {
    let trimmed = line.trim_start();
    if !trimmed.starts_with('{') {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

/// One worker slot.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkerSlot {
    /// The item in hand, if busy.
    pub task: Option<Task>,
}

/// What a busy worker is doing, and since when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub job: String,
    pub label: String,
    pub since: Instant,
}

/// The current stage's progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageProgress {
    pub name: String,
    pub done: u64,
    pub failed: u64,
    /// Deliberately not saved; never counted as failed.
    pub rejected: u64,
    /// 0 when unknown.
    pub total: usize,
}

impl StageProgress {
    /// `(done, total)` for a determinate progress bar, when the total is known.
    pub fn fraction(&self) -> Option<(usize, usize)> {
        (self.total > 0).then(|| ((self.done as usize).min(self.total), self.total))
    }
}

/// Everything the overlay needs to draw a scrape in progress.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScrapeMonitor {
    /// "incremental" or "full", once the run has started.
    pub mode: Option<String>,
    /// One entry per worker slot.
    pub workers: Vec<WorkerSlot>,
    /// The stage running now.
    pub stage: Option<StageProgress>,
    /// The final tally, once the run has finished.
    pub summary: Option<Summary>,
}

impl ScrapeMonitor {
    /// Folds one event into the state; `now` stamps workers going busy.
    pub fn apply(&mut self, event: ProgressEvent, now: Instant) {
        match event {
            ProgressEvent::Start { workers, mode } => {
                self.mode = Some(mode);
                self.workers = vec![WorkerSlot::default(); workers];
            }
            ProgressEvent::Stage { stage, total } => {
                self.stage = Some(StageProgress {
                    name: stage,
                    done: 0,
                    failed: 0,
                    rejected: 0,
                    total,
                });
            }
            ProgressEvent::Worker { worker, state } => {
                if let Some(slot) = self.workers.get_mut(worker) {
                    slot.task = match state {
                        WorkerState::Busy { job, label } => Some(Task {
                            job,
                            label,
                            since: now,
                        }),
                        WorkerState::Idle => None,
                    };
                }
            }
            ProgressEvent::Count {
                stage,
                done,
                failed,
                rejected,
                total,
            } => {
                self.stage = Some(StageProgress {
                    name: stage,
                    done,
                    failed,
                    rejected,
                    total,
                });
            }
            ProgressEvent::Finish(summary) => {
                self.summary = Some(summary);
                self.stop();
            }
        }
    }

    /// Frees every worker: nothing is in hand once the run is over.
    pub fn stop(&mut self) {
        for slot in &mut self.workers {
            slot.task = None;
        }
    }

    /// How many workers are busy.
    pub fn busy(&self) -> usize {
        self.workers.iter().filter(|w| w.task.is_some()).count()
    }

    /// Whether there is anything to draw (the scraper speaks the protocol).
    pub fn is_active(&self) -> bool {
        !self.workers.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// The lines below are copied verbatim from the Go reporter's contract
    /// test (scraper-go/internal/progress/progress_test.go).
    #[test]
    fn parses_every_documented_event() {
        assert_eq!(
            parse_event(r#"{"type":"start","workers":16,"mode":"incremental"}"#),
            Some(ProgressEvent::Start {
                workers: 16,
                mode: "incremental".into()
            })
        );
        assert_eq!(
            parse_event(r#"{"type":"stage","stage":"fighters","total":340}"#),
            Some(ProgressEvent::Stage {
                stage: "fighters".into(),
                total: 340
            })
        );
        assert_eq!(
            parse_event(
                r#"{"type":"worker","worker":0,"state":"busy","job":"fighter","label":"Jon Jones"}"#
            ),
            Some(ProgressEvent::Worker {
                worker: 0,
                state: WorkerState::Busy {
                    job: "fighter".into(),
                    label: "Jon Jones".into()
                }
            })
        );
        assert_eq!(
            parse_event(r#"{"type":"worker","worker":0,"state":"idle"}"#),
            Some(ProgressEvent::Worker {
                worker: 0,
                state: WorkerState::Idle
            })
        );
        assert_eq!(
            parse_event(
                r#"{"type":"count","stage":"events","done":12,"failed":1,"rejected":2,"total":340}"#
            ),
            Some(ProgressEvent::Count {
                stage: "events".into(),
                done: 12,
                failed: 1,
                rejected: 2,
                total: 340
            })
        );
        let finish = parse_event(
            r#"{"type":"finish","fighters_new":2,"fighters_refreshed":0,"fighters_skipped":0,"fighters_failed":0,"events_new":1,"events_refreshed":7,"events_rejected":3,"events_skipped":0,"events_failed":0,"elapsed_ms":5120}"#,
        );
        assert!(matches!(
            finish,
            Some(ProgressEvent::Finish(Summary {
                fighters_new: 2,
                events_new: 1,
                events_refreshed: 7,
                events_rejected: 3,
                elapsed_ms: 5120,
                ..
            }))
        ));
    }

    #[test]
    fn a_finish_line_from_an_older_scraper_still_parses() {
        // Scrapers built before `events_refreshed` existed omit it.
        let finish = parse_event(
            r#"{"type":"finish","fighters_new":2,"fighters_refreshed":0,"fighters_skipped":0,"fighters_failed":0,"events_new":1,"events_skipped":0,"events_failed":0,"elapsed_ms":5120}"#,
        );
        assert!(matches!(
            finish,
            Some(ProgressEvent::Finish(Summary {
                events_new: 1,
                events_refreshed: 0,
                events_rejected: 0,
                ..
            }))
        ));
    }

    #[test]
    fn ordinary_log_lines_are_not_events() {
        assert_eq!(parse_event("saved event 1/3"), None);
        assert_eq!(parse_event("2026/12/08 events: saved \"UFC 300\""), None);
        assert_eq!(parse_event("{not json"), None);
        assert_eq!(parse_event(r#"{"type":"unknown"}"#), None);
    }

    #[test]
    fn workers_track_busy_and_idle() {
        let mut m = ScrapeMonitor::default();
        let t0 = Instant::now();
        m.apply(
            ProgressEvent::Start {
                workers: 2,
                mode: "full".into(),
            },
            t0,
        );
        assert!(m.is_active());
        assert_eq!(m.busy(), 0);
        m.apply(
            parse_event(r#"{"type":"worker","worker":1,"state":"busy","job":"fight","label":"UFC 1 · bout 1/2"}"#)
                .unwrap(),
            t0 + Duration::from_secs(1),
        );
        assert_eq!(m.busy(), 1);
        let task = m.workers[1].task.as_ref().unwrap();
        assert_eq!(
            (task.job.as_str(), task.label.as_str()),
            ("fight", "UFC 1 · bout 1/2")
        );
        assert_eq!(task.since, t0 + Duration::from_secs(1));
        m.apply(
            parse_event(r#"{"type":"worker","worker":1,"state":"idle"}"#).unwrap(),
            t0,
        );
        assert_eq!(m.busy(), 0);
    }

    #[test]
    fn counts_drive_the_stage_and_finish_clears_workers() {
        let mut m = ScrapeMonitor::default();
        let now = Instant::now();
        m.apply(
            parse_event(r#"{"type":"start","workers":1,"mode":"incremental"}"#).unwrap(),
            now,
        );
        m.apply(
            parse_event(r#"{"type":"stage","stage":"events","total":0}"#).unwrap(),
            now,
        );
        assert_eq!(m.stage.as_ref().unwrap().fraction(), None, "unknown total");
        m.apply(
            parse_event(r#"{"type":"count","stage":"fighters","done":3,"failed":1,"total":4}"#)
                .unwrap(),
            now,
        );
        let stage = m.stage.as_ref().unwrap();
        assert_eq!(
            (stage.name.as_str(), stage.failed, stage.rejected),
            ("fighters", 1, 0),
            "a count line without `rejected` (an older scraper) reads as 0"
        );
        assert_eq!(stage.fraction(), Some((3, 4)));

        m.apply(
            parse_event(
                r#"{"type":"worker","worker":0,"state":"busy","job":"index","label":"letter a"}"#,
            )
            .unwrap(),
            now,
        );
        m.apply(
            parse_event(r#"{"type":"finish","fighters_new":0,"fighters_refreshed":0,"fighters_skipped":0,"fighters_failed":0,"events_new":0,"events_skipped":1,"events_failed":0,"elapsed_ms":9}"#)
                .unwrap(),
            now,
        );
        assert_eq!(m.busy(), 0);
        assert_eq!(m.summary.unwrap().events_skipped, 1);
    }

    #[test]
    fn a_worker_outside_the_announced_slots_is_ignored() {
        let mut m = ScrapeMonitor::default();
        for line in [
            r#"{"type":"start","workers":2,"mode":"full"}"#,
            r#"{"type":"worker","worker":2,"state":"busy","job":"fighter","label":"X"}"#,
        ] {
            m.apply(parse_event(line).unwrap(), Instant::now());
        }
        assert_eq!(m.workers.len(), 2);
        assert_eq!(m.busy(), 0);
    }
}
