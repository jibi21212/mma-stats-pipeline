//! Application state and the pure update/transition layer.
//!
//! `App` holds all UI state; the render functions in `ui::` read it, and the
//! event loop in `main` feeds input + ticks to it. Logic is kept pure and
//! testable (no terminal I/O); side-effecting collaborators (DB, prediction
//! engine, jobs) are held as owned handles and driven from the update methods.
//!
//! Navigation is a SCREEN STACK (no hotkey jumps) with menu-driven push and
//! Esc/Backspace pop; long actions (scrape, train, model load) run on
//! BACKGROUND threads that `on_tick` polls, so the loop never blocks.
//!
//! One module per concern: [`screen`] (the stack's screens and menus),
//! [`keys`] (key interpretation and dispatch), [`menus`] (Home and Database
//! hubs), [`browse`] (events, cards, fighter search and profiles),
//! [`predict`] (matchups, snapshots, upcoming cards), [`eligibility`]
//! (matchup gating and the weight-class filter), [`scrape`] and [`model`].

mod browse;
mod eligibility;
mod keys;
mod menus;
mod model;
mod predict;
mod scrape;
mod screen;

pub use browse::{EventFightsState, EventsState, FighterProfileState, FighterSearchState};
pub use eligibility::EligibilityState;
pub use predict::{PredictSlot, PredictState, PredictView, UpcomingFightPrediction};
pub use scrape::ScrapeState;
pub use screen::{DATABASE_MENU, HOME_MENU, Screen};

use std::path::Path;

use anyhow::Result;
use mma_data::{DataError, Database, DbSummary, LatestCard};

use crate::config::Config;
use crate::engine::{Engine, LoadEvent, LoadProblem};
use crate::jobs::{JobKind, JobStatus, RunningJob};
use crate::radar::RadarOverlay;

/// The empty state shown wherever data is needed before the first scrape.
pub const NO_DATABASE: &str = "No database yet: run a scrape from the Scrape screen";

/// Opens the database read-only; `None` while the scraper has not created it.
pub fn open_database(path: &Path) -> mma_data::Result<Option<Database>> {
    match Database::open(path) {
        Ok(db) => Ok(Some(db)),
        Err(DataError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The complete application state.
///
/// Owns the side-effecting collaborators (DB, engine) plus the nav stack, menu
/// selections, per-screen state, the running-job slot, and the animation frame
/// counter. `should_quit` is checked by the event loop each tick.
pub struct App {
    /// Resolved configuration.
    pub config: Config,
    /// Read-only DB handle, `None` until a scrape has created the database.
    pub db: Option<Database>,
    /// The fight predictor, loaded in the background.
    pub engine: Engine,
    /// Set to true to exit the event loop.
    pub should_quit: bool,
    /// Transient status line shown at the bottom of the UI.
    pub status_line: Option<String>,

    /// Navigation stack; current screen = last element, always non-empty.
    pub nav: Vec<Screen>,
    /// Legacy tick counter: incremented once per `on_tick`. Retained for any
    /// per-tick housekeeping; the ANIMATION clock is time-based (see
    /// [`App::anim_frame`]) so motion speed is independent of the redraw rate.
    pub frame: usize,
    /// Animation epoch: the instant the app started. The integer animation frame
    /// index is derived from elapsed wall-clock time at [`crate::anim::ANIM_FPS`]
    /// ([`App::anim_frame`]), so the intro + loading choreography play at a
    /// constant ~30 fps no matter how often the screen is redrawn.
    pub anim_start: std::time::Instant,
    /// The in-flight (or just-finished) background job, if any. While `Some` the
    /// active screen renders the loading overlay.
    pub job: Option<RunningJob>,

    /// Selection index on the Home menu (0..HOME_MENU.len()).
    pub home_selected: usize,
    /// Selection index on the Database sub-menu (0..DATABASE_MENU.len()).
    pub database_selected: usize,

    /// Cached DB-wide summary for the header / home poster.
    pub summary: Option<DbSummary>,
    /// Cached newest numbered UFC card for the home poster.
    pub latest_card: Option<LatestCard>,
    /// Fighters the predictor can rate (sorted names), empty without a model.
    pub roster: Vec<String>,
    /// Eligibility policy + per-fighter divisions from the loaded predictor.
    pub eligibility: EligibilityState,

    pub search: FighterSearchState,
    pub fighter: FighterProfileState,
    pub predict: PredictState,
    pub events: EventsState,
    pub event_fights: EventFightsState,
    pub scrape: ScrapeState,
    /// Live scrape-telemetry status (`traces: Jaeger :16686 + file` or file-only).
    /// Refreshed when entering the Scrape screen and again at scrape spawn.
    pub scrape_traces_status: String,
    /// Garnish radar overlay (Predict / Find-a-fighter / Fighter profile).
    pub radar: Option<RadarOverlay>,
}

impl App {
    /// Build the application and prime the DB summary + latest card. The
    /// roster arrives once the engine finishes loading (see [`App::on_tick`]).
    pub fn new(config: Config, db: Option<Database>, engine: Engine) -> App {
        let mut app = App {
            config,
            db,
            engine,
            should_quit: false,
            status_line: None,
            nav: vec![Screen::Home],
            frame: 0,
            anim_start: std::time::Instant::now(),
            job: None,
            home_selected: 0,
            database_selected: 0,
            summary: None,
            latest_card: None,
            roster: Vec::new(),
            eligibility: EligibilityState::default(),
            search: FighterSearchState::default(),
            fighter: FighterProfileState::default(),
            predict: PredictState::default(),
            events: EventsState::default(),
            event_fights: EventFightsState::default(),
            scrape: ScrapeState::default(),
            scrape_traces_status: String::new(),
            radar: None,
        };

        app.refresh_db_summary();
        app
    }

    /// The current (top-of-stack) screen.
    pub fn current(&self) -> &Screen {
        // `nav` is never empty (constructed with Home, pop keeps >= 1).
        self.nav.last().expect("nav stack is never empty")
    }

    /// Push `screen`, making it current, then load any data it needs.
    pub fn push(&mut self, screen: Screen) {
        self.radar = None;
        self.nav.push(screen);
        self.on_enter_current();
    }

    /// Pop one level (Esc / Backspace). No-op at the root (Home stays). Returns
    /// true if a pop actually happened.
    pub fn pop(&mut self) -> bool {
        self.radar = None;
        if self.nav.len() > 1 {
            self.nav.pop();
            self.on_enter_current();
            true
        } else {
            false
        }
    }

    /// Clear the stack back to Home (the Home key).
    pub fn go_home(&mut self) {
        self.radar = None;
        self.nav.truncate(1); // keep the root Home
        self.home_selected = 0;
        self.on_enter_current();
    }

    /// The database, for the screens that read it.
    pub(super) fn db(&self) -> mma_data::Result<&Database> {
        self.db
            .as_ref()
            .ok_or_else(|| DataError::NotFound(self.config.db_path.clone()))
    }

    /// True when the current screen can only show [`NO_DATABASE`].
    pub fn awaiting_data(&self) -> bool {
        self.db.is_none()
            && !matches!(
                self.current(),
                Screen::Home | Screen::Scrape | Screen::Model
            )
    }

    /// Lazily load whatever the now-current screen needs to render.
    pub(super) fn on_enter_current(&mut self) {
        if self.awaiting_data() {
            return;
        }
        match self.current().clone() {
            Screen::Database => self.database_selected = 0,
            Screen::Events => self.reload_events(),
            Screen::EventFights { event_id } => self.load_event_fights(event_id),
            Screen::FighterSearch => {
                if self.search.filtered.is_empty() {
                    self.reload_search_list();
                }
            }
            Screen::Fighter { name } => self.load_fighter_profile(&name),
            Screen::Predict => {
                self.refresh_predict_pool();
                self.recompute_predict_candidates();
            }
            Screen::Scrape => self.refresh_scrape_traces_status(),
            _ => {}
        }
    }

    /// Whether the event loop should exit.
    pub fn should_quit(&self) -> bool {
        self.should_quit
    }

    /// Refresh the cached DB summary + latest-card poster headline.
    pub fn refresh_db_summary(&mut self) {
        let Some(db) = self.db.as_ref() else { return };
        match db.summary() {
            Ok(s) => self.summary = Some(s),
            Err(e) => self.status_line = Some(format!("DB summary failed: {e}")),
        }
        match db.latest_numbered_card() {
            Ok(c) => self.latest_card = c,
            Err(e) => self.status_line = Some(format!("Latest card lookup failed: {e}")),
        }
    }

    /// Fold a finished model load into the roster, the eligibility cache and
    /// the Predict screen, re-running every held prediction on the new model.
    /// A finished job's outcome stays on the status line while its overlay is up.
    pub(super) fn on_engine_event(&mut self, event: LoadEvent) {
        let job_outcome = self
            .job_status()
            .is_some_and(|status| status.is_finished())
            .then(|| self.status_line.clone());
        let selected_class = self.selected_weight_class().copied();
        match self.engine.predictor() {
            Some(predictor) => {
                self.roster = predictor.roster().map(str::to_string).collect();
                self.eligibility = EligibilityState::from_predictor(predictor);
            }
            None => {
                self.roster.clear();
                self.eligibility = EligibilityState::default();
            }
        }
        self.predict.weight_class = self.eligibility.class_index(selected_class);
        self.status_line = Some(match event {
            LoadEvent::Loaded => format!("Model loaded ({} fighters).", self.roster.len()),
            LoadEvent::Problem(LoadProblem::Missing) => {
                "No trained model yet: train one on the Model screen.".to_string()
            }
            LoadEvent::Problem(LoadProblem::Failed(e)) => format!("Model unusable: {e}"),
        });
        self.refresh_predict_pool();
        self.recompute_predict_candidates();
        self.predict.picker_open = false;
        self.run_manual_prediction();
        self.reload_held_card();
        if let Some(outcome) = job_outcome {
            self.status_line = outcome;
        }
    }

    /// Periodic tick: advance the animation clock, pick up a finished model
    /// load and drain the job channel. NEVER blocks.
    pub fn on_tick(&mut self) -> Result<()> {
        self.frame = self.frame.wrapping_add(1);

        if let Some(event) = self.engine.poll() {
            self.on_engine_event(event);
        }

        if let Some(job) = self.job.as_mut()
            && let Some(success) = job.drain()
        {
            let kind = job.kind;
            self.on_job_complete(kind, success);
        }
        Ok(())
    }

    /// Picks up the database once the first scrape has created it.
    fn open_new_database(&mut self) {
        if self.db.is_some() {
            return;
        }
        match open_database(&self.config.db_path) {
            Ok(db) => self.db = db,
            Err(e) => {
                if let Some(job) = self.job.as_mut() {
                    job.push_log(e.to_string());
                }
            }
        }
    }

    /// Run side effects after a job finishes: scrape -> refresh the DB summary
    /// and reload the model (new fights change every career); train -> reload
    /// the model. The finished log stays on screen until dismissed.
    pub(super) fn on_job_complete(&mut self, kind: JobKind, success: bool) {
        let verb = kind.label();
        if let Some(job) = self.job.as_mut() {
            if success {
                job.push_log(format!("$ {verb} finished OK"));
            } else {
                job.push_log(format!("$ {verb} exited with errors"));
            }
        }

        if kind == JobKind::Scrape {
            self.open_new_database();
            self.refresh_db_summary();
            // The screen under the overlay may have been waiting for data.
            self.on_enter_current();
        }
        self.engine.reload();
        self.status_line = Some(format!(
            "{verb} {}: press Esc/Enter to dismiss.",
            if success { "complete" } else { "failed" }
        ));
    }

    /// True when a job overlay should be drawn over the current screen.
    pub fn job_active(&self) -> bool {
        self.job.is_some()
    }

    /// The current job status, if any.
    pub fn job_status(&self) -> Option<JobStatus> {
        self.job.as_ref().map(|j| j.status)
    }

    /// The integer ANIMATION frame index derived from elapsed wall-clock time at
    /// [`crate::anim::ANIM_FPS`]. All animation generators (`anim::*`) take this so the
    /// motion plays at a constant speed regardless of how often the loop redraws
    /// (decoupled from the input-poll cadence). PURE w.r.t. the clock.
    pub fn anim_frame(&self) -> usize {
        let ms = self.anim_start.elapsed().as_millis() as u64;
        (ms * crate::anim::ANIM_FPS / 1000) as usize
    }

    /// Whether anything on screen is currently ANIMATING and therefore needs a
    /// fast (time-based) redraw cadence: a background job is in flight OR the
    /// one-shot intro is still playing on Home. When neither is true the screen
    /// is static and the loop can idle on a slow input poll to keep the CPU calm.
    pub fn is_animating(&self) -> bool {
        // A running job animates the spinner/progress strip; a FINISHED job's
        // overlay is frozen (see ui::loading), so it does NOT keep us redrawing.
        let job_running = matches!(self.job_status(), Some(JobStatus::Running));
        let intro_playing =
            matches!(self.current(), Screen::Home) && !crate::anim::intro_done(self.anim_frame());
        job_running || intro_playing
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::jobs::JobMsg;

    #[test]
    fn job_lifecycle_running_to_done() {
        let (tx, rx) = mpsc::channel();
        let mut job = RunningJob::new(JobKind::Scrape, rx);
        assert_eq!(job.status, JobStatus::Running);
        assert!(!job.status.is_finished());

        tx.send(JobMsg::Line("saved event 1/2".into())).unwrap();
        tx.send(JobMsg::Progress(1, 2)).unwrap();
        tx.send(JobMsg::Done(true)).unwrap();

        let completed = job.drain();
        assert_eq!(completed, Some(true));
        assert_eq!(job.status, JobStatus::Done);
        assert!(job.status.is_finished());
        assert_eq!(job.progress, Some((1, 2)));
        assert!(job.log.iter().any(|l| l.contains("saved event 1/2")));
    }

    #[test]
    fn job_lifecycle_failure_marks_failed() {
        let (tx, rx) = mpsc::channel();
        let mut job = RunningJob::new(JobKind::Train, rx);
        tx.send(JobMsg::Done(false)).unwrap();
        assert_eq!(job.drain(), Some(false));
        assert_eq!(job.status, JobStatus::Failed);
    }
}
