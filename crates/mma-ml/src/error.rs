//! Errors from training, persisting and loading the predictor.

use std::path::PathBuf;

use chrono::NaiveDate;

/// Everything that can go wrong outside a single prediction.
#[derive(Debug, thiserror::Error)]
pub enum MlError {
    /// The database could not be opened or queried.
    #[error(transparent)]
    Data(#[from] mma_data::DataError),
    /// There are no decisive fights to learn from.
    #[error("no decisive fights in the database; scrape some data before training")]
    NoTrainingData,
    /// Every fight is on or after the cutoff.
    #[error("no fights before {0}; the training set is empty")]
    EmptyTrainingSet(NaiveDate),
    /// Every fight is before the cutoff.
    #[error("no fights on or after {0}; the test set is empty, so the model cannot be evaluated")]
    EmptyTestSet(NaiveDate),
    /// No model has been trained yet.
    #[error("no trained model at {}; train one first", .0.display())]
    ModelMissing(PathBuf),
    /// The model file could not be read or written.
    #[error("could not access model file {}: {source}", path.display())]
    ModelIo {
        /// The model file.
        path: PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },
    /// The model file is not valid JSON for this version.
    #[error("model file {} is unreadable ({source}); retrain the model", path.display())]
    ModelFormat {
        /// The model file.
        path: PathBuf,
        /// The underlying parse error.
        source: serde_json::Error,
    },
    /// The model was written by an incompatible version.
    #[error("model file {} was built by an incompatible version; retrain the model", path.display())]
    ModelIncompatible {
        /// The model file.
        path: PathBuf,
    },
}

/// Shorthand for results in this crate.
pub type Result<T, E = MlError> = std::result::Result<T, E>;
