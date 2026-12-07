//! The trained model on disk: one self-describing JSON file.
//!
//! Only what cannot be recomputed is stored: the fitted classifier, the
//! method prior and the training metrics. Fighter snapshots are rebuilt from
//! the database whenever the predictor loads, so predictions always reflect
//! the latest scrape without retraining.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use mma_data::Database;

use crate::error::{MlError, Result};
use crate::features::FEATURE_NAMES;
use crate::history::FightHistory;
use crate::method::MethodPrior;
use crate::model::Classifier;
use crate::training::{TrainedModel, TrainingConfig, TrainingReport, TrainingStage, train};

/// Bumped whenever the file layout or the feature encoding changes.
pub const FORMAT_VERSION: u32 = 1;

/// The model's file name inside the data directory.
pub const FILE_NAME: &str = "predictor.json";

/// A persisted, ready-to-serve model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelArtifact {
    /// Layout version; see [`FORMAT_VERSION`].
    pub format_version: u32,
    /// When training finished.
    pub trained_at: DateTime<Utc>,
    /// The feature columns the classifier expects, in order.
    pub feature_names: Vec<String>,
    /// The fitted classifier.
    pub classifier: Classifier,
    /// The method-of-victory prior.
    pub method_prior: MethodPrior,
    /// Test-period metrics.
    pub report: TrainingReport,
}

impl ModelArtifact {
    /// Wraps a freshly trained model.
    pub fn new(model: TrainedModel, trained_at: DateTime<Utc>) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            trained_at,
            feature_names: FEATURE_NAMES.iter().map(|s| (*s).to_string()).collect(),
            classifier: model.classifier,
            method_prior: model.method_prior,
            report: model.report,
        }
    }

    /// Writes the artifact atomically: a reader never sees a half-written file.
    pub fn save(&self, path: &Path) -> Result<()> {
        let io_error = |source| MlError::ModelIo {
            path: path.to_path_buf(),
            source,
        };
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(dir).map_err(io_error)?;
        let json = serde_json::to_vec_pretty(self).map_err(|source| MlError::ModelFormat {
            path: path.to_path_buf(),
            source,
        })?;
        let tmp = temp_path(path);
        let write = || -> std::io::Result<()> {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&json)?;
            file.sync_all()?;
            fs::rename(&tmp, path)
        };
        write().map_err(|e| {
            let _ = fs::remove_file(&tmp);
            io_error(e)
        })
    }

    /// Reads and validates an artifact.
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                MlError::ModelMissing(path.to_path_buf())
            } else {
                MlError::ModelIo {
                    path: path.to_path_buf(),
                    source,
                }
            }
        })?;
        let incompatible = || MlError::ModelIncompatible {
            path: path.to_path_buf(),
        };
        let version: VersionProbe =
            serde_json::from_slice(&bytes).map_err(|source| MlError::ModelFormat {
                path: path.to_path_buf(),
                source,
            })?;
        if version.format_version != FORMAT_VERSION {
            return Err(incompatible());
        }
        let artifact: Self =
            serde_json::from_slice(&bytes).map_err(|source| MlError::ModelFormat {
                path: path.to_path_buf(),
                source,
            })?;
        if artifact.feature_names != FEATURE_NAMES {
            return Err(incompatible());
        }
        Ok(artifact)
    }
}

/// Reads only the version, so an old layout is reported as incompatible
/// rather than as a confusing parse error.
#[derive(Deserialize)]
struct VersionProbe {
    format_version: u32,
}

fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

/// What [`train_and_save`] produced.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedModel {
    /// The hold-out report of the saved model.
    pub report: TrainingReport,
    /// Fighters with at least one decisive fight (the predictable roster).
    pub fighters: usize,
}

/// Trains on every fight in the database at `db_path` and saves the artifact
/// atomically to `model_path`: the one-call path the CLI and the TUI share.
pub fn train_and_save(
    db_path: &Path,
    model_path: &Path,
    config: &TrainingConfig,
    progress: impl FnMut(TrainingStage),
) -> Result<SavedModel> {
    let db = Database::open(db_path)?;
    let history = FightHistory::load(&db)?;
    let model = train(&history, config, progress)?;
    let report = model.report.clone();
    ModelArtifact::new(model, Utc::now()).save(model_path)?;
    Ok(SavedModel {
        report,
        fighters: history.fighter_names().count(),
    })
}
