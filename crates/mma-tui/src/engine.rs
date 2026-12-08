//! The fight predictor, loaded and served in-process.
//!
//! Loading reads the model file and replays every fight in the database, which
//! takes a moment on a full database, so it runs on a background thread. The
//! event loop calls [`Engine::poll`] every tick to pick up the result; until
//! then the previous predictor (if any) keeps answering, so a reload after a
//! scrape or a retrain never blanks the Predict screen.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use mma_ml::MlError;
use mma_ml::predictor::Predictor;

/// Why the last load produced no predictor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadProblem {
    /// No model has been trained yet.
    Missing,
    /// The model file exists but could not be used.
    Failed(String),
}

/// What the Model screen and status line report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineStatus<'a> {
    /// The first load is still running.
    Loading,
    /// A predictor is answering (and a reload may be running behind it).
    Ready { reloading: bool },
    /// The last load found no model.
    Missing,
    /// The last load failed.
    Failed(&'a str),
}

/// What [`Engine::poll`] observed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadEvent {
    /// A new predictor replaced the old one.
    Loaded,
    /// The load finished without a predictor.
    Problem(LoadProblem),
}

type LoadResult = Result<Predictor, MlError>;

/// `error` followed by every underlying cause its message does not already
/// include.
pub fn error_chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(next) = cause {
        let message = next.to_string();
        if !text.contains(&message) {
            text = format!("{text}: {message}");
        }
        cause = next.source();
    }
    text
}

/// Owns the current predictor and any load in flight.
pub struct Engine {
    model_path: PathBuf,
    db_path: PathBuf,
    predictor: Option<Predictor>,
    problem: Option<LoadProblem>,
    pending: Option<Receiver<LoadResult>>,
}

impl Engine {
    /// Starts loading the model at `model_path` against the database at
    /// `db_path`; returns immediately.
    pub fn start(model_path: PathBuf, db_path: PathBuf) -> Self {
        let mut engine = Self {
            model_path,
            db_path,
            predictor: None,
            problem: None,
            pending: None,
        };
        engine.reload();
        engine
    }

    /// Reloads the model and fight history in the background (after a scrape
    /// or a retrain). A load already in flight is superseded.
    pub fn reload(&mut self) {
        let (tx, rx) = mpsc::channel();
        let (model, db) = (self.model_path.clone(), self.db_path.clone());
        thread::spawn(move || {
            let _ = tx.send(Predictor::load(&model, &db));
        });
        self.pending = Some(rx);
    }

    /// Picks up a finished load, if any. Never blocks.
    pub fn poll(&mut self) -> Option<LoadEvent> {
        let outcome = match self.pending.as_ref()?.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(MlError::ModelMissing(self.model_path.clone())),
        };
        self.pending = None;
        Some(self.apply(outcome))
    }

    fn apply(&mut self, outcome: LoadResult) -> LoadEvent {
        match outcome {
            Ok(predictor) => {
                self.predictor = Some(predictor);
                self.problem = None;
                LoadEvent::Loaded
            }
            Err(error) => {
                let problem = match error {
                    MlError::ModelMissing(_) => LoadProblem::Missing,
                    other => LoadProblem::Failed(error_chain(&other)),
                };
                // A failed reload must not leave a stale model answering for a
                // file that is gone or broken.
                self.predictor = None;
                self.problem = Some(problem.clone());
                LoadEvent::Problem(problem)
            }
        }
    }

    /// The predictor currently answering, if any.
    pub fn predictor(&self) -> Option<&Predictor> {
        self.predictor.as_ref()
    }

    /// The predictor, or why there is none to answer.
    pub fn require(&self) -> Result<&Predictor, &'static str> {
        self.predictor().ok_or(match self.status() {
            EngineStatus::Loading => "the model is still loading",
            EngineStatus::Failed(_) => "the model file is unusable; retrain it",
            EngineStatus::Missing | EngineStatus::Ready { .. } => "train one on the Model screen",
        })
    }

    /// The model file this engine loads.
    pub fn model_path(&self) -> &Path {
        &self.model_path
    }

    /// Whether a load is in flight.
    pub fn is_loading(&self) -> bool {
        self.pending.is_some()
    }

    /// A summary for display.
    pub fn status(&self) -> EngineStatus<'_> {
        match (&self.predictor, &self.problem) {
            (Some(_), _) => EngineStatus::Ready {
                reloading: self.is_loading(),
            },
            (None, _) if self.is_loading() => EngineStatus::Loading,
            (None, Some(LoadProblem::Failed(message))) => EngineStatus::Failed(message),
            (None, _) => EngineStatus::Missing,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn settle(engine: &mut Engine) -> LoadEvent {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(event) = engine.poll() {
                return event;
            }
            assert!(Instant::now() < deadline, "load never finished");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_missing_model_is_reported_as_missing_after_loading() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = Engine::start(dir.path().join("none.json"), dir.path().join("none.db"));
        assert_eq!(engine.status(), EngineStatus::Loading);
        assert_eq!(
            settle(&mut engine),
            LoadEvent::Problem(LoadProblem::Missing)
        );
        assert_eq!(engine.status(), EngineStatus::Missing);
        assert!(engine.predictor().is_none());
    }

    #[test]
    fn an_unreadable_model_is_reported_as_failed() {
        let dir = tempfile::tempdir().unwrap();
        let model = dir.path().join("broken.json");
        std::fs::write(&model, "not json").unwrap();
        let mut engine = Engine::start(model, dir.path().join("none.db"));
        let LoadEvent::Problem(LoadProblem::Failed(message)) = settle(&mut engine) else {
            panic!("expected a failure");
        };
        assert!(message.contains("broken.json"), "{message}");
        assert!(message.contains("line 1 column"), "{message}");
        assert!(matches!(engine.status(), EngineStatus::Failed(_)));
    }
}
