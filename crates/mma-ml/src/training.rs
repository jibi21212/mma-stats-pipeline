//! Training both candidate models and keeping the better one.
//!
//! The split is temporal: fights before the cutoff train, fights on or after
//! it test. Models are compared by test log-loss, the metric that rewards
//! honest probabilities rather than lucky coin-flips.

use std::fmt;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::dataset::Dataset;
use crate::error::{MlError, Result};
use crate::evaluation::{Baselines, Scores};
use crate::history::{FightHistory, HistoricalBout};
use crate::method::{MethodGrade, MethodPrior, MethodSample};
use crate::model::{Classifier, ModelKind};

/// Test accuracy above this is a red flag for temporal leakage: honest MMA
/// models land around 60-65%.
pub const LEAKAGE_ACCURACY: f64 = 0.70;

/// Knobs for a training run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrainingConfig {
    /// First day of the test period.
    pub test_cutoff: NaiveDate,
    /// Shrinkage strength of the method-of-victory prior.
    pub method_kappa: f64,
}

impl Default for TrainingConfig {
    fn default() -> Self {
        Self {
            test_cutoff: NaiveDate::from_ymd_opt(2023, 1, 1).expect("valid date"),
            method_kappa: MethodPrior::DEFAULT_KAPPA,
        }
    }
}

/// What a training run is doing, for progress displays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainingStage {
    /// Building mirrored feature rows from the fight history.
    BuildingDataset {
        /// Decisive fights in the history.
        fights: usize,
    },
    /// Fitting one candidate.
    Fitting(ModelKind),
    /// Scoring the candidates on the test period.
    Evaluating,
}

impl fmt::Display for TrainingStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BuildingDataset { fights } => write!(f, "building features from {fights} fights"),
            Self::Fitting(kind) => write!(f, "fitting {kind}"),
            Self::Evaluating => f.write_str("evaluating on the test period"),
        }
    }
}

/// One candidate's test-period scores.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CandidateScores {
    /// Which candidate.
    pub kind: ModelKind,
    /// Its scores.
    pub scores: Scores,
}

/// Everything a training run measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrainingReport {
    /// First day of the test period.
    pub test_cutoff: NaiveDate,
    /// Training rows (two per fight).
    pub n_train: usize,
    /// Test rows (two per fight).
    pub n_test: usize,
    /// Every candidate's scores, in training order.
    pub candidates: Vec<CandidateScores>,
    /// The candidate with the lowest test log-loss.
    pub best: ModelKind,
    /// Model-free reference points.
    pub baselines: Baselines,
    /// Held-out grade of the method-of-victory prior.
    pub method: MethodGrade,
}

impl TrainingReport {
    /// The chosen model's scores.
    pub fn best_scores(&self) -> Scores {
        self.candidates
            .iter()
            .find(|c| c.kind == self.best)
            .map(|c| c.scores)
            .expect("the best candidate was scored")
    }

    /// Whether the test accuracy is suspiciously high.
    pub fn suggests_leakage(&self) -> bool {
        self.best_scores().accuracy > LEAKAGE_ACCURACY
    }
}

impl fmt::Display for TrainingReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "=== Fight-outcome predictor: temporal hold-out metrics ==="
        )?;
        writeln!(
            f,
            "Temporal split: train < {} <= test   (train={} rows, test={} rows; 2 rows per fight)",
            self.test_cutoff, self.n_train, self.n_test
        )?;
        writeln!(f)?;
        writeln!(
            f,
            "{:<28}{:>10}{:>11}{:>9}",
            "model", "accuracy", "log_loss", "brier"
        )?;
        writeln!(f, "{}", "-".repeat(58))?;
        for c in &self.candidates {
            let star = if c.kind == self.best { " *" } else { "" };
            let name = format!("{}{star}", c.kind);
            let s = c.scores;
            writeln!(
                f,
                "{name:<28}{:>10.4}{:>11.4}{:>9.4}",
                s.accuracy, s.log_loss, s.brier
            )?;
        }
        writeln!(f, "{}", "-".repeat(58))?;
        let b = self.baselines;
        writeln!(f, "{:<28}{:>10.4}", "baseline: higher Elo", b.higher_elo)?;
        writeln!(
            f,
            "{:<28}{:>10.4}",
            "baseline: more experienced", b.more_experienced
        )?;
        writeln!(
            f,
            "{:<28}{:>10.4}",
            "baseline: base rate (A wins)", b.base_rate
        )?;
        writeln!(f)?;
        writeln!(f, "Best model (by test log-loss): {}", self.best)?;
        if let (Some(model), Some(baseline)) = (self.method.log_loss, self.method.baseline_log_loss)
        {
            writeln!(
                f,
                "Method of victory (held-out, n={}): log-loss {model:.4} vs base-rate baseline {baseline:.4}",
                self.method.n_test
            )?;
        }
        if self.suggests_leakage() {
            writeln!(
                f,
                "WARNING: test accuracy > {:.0}% is a red flag for temporal leakage; \
                 honest MMA models land around 60-65%. Investigate the feature builder.",
                LEAKAGE_ACCURACY * 100.0
            )?;
        }
        Ok(())
    }
}

/// The outcome of a training run: the chosen classifier and what it scored.
#[derive(Debug, Clone, PartialEq)]
pub struct TrainedModel {
    /// The chosen classifier, fitted on the training period.
    pub classifier: Classifier,
    /// The method-of-victory prior, estimated on the training period.
    pub method_prior: MethodPrior,
    /// Metrics from the test period.
    pub report: TrainingReport,
}

/// Trains every candidate on the history and keeps the best by log-loss.
pub fn train(
    history: &FightHistory,
    config: &TrainingConfig,
    mut progress: impl FnMut(TrainingStage),
) -> Result<TrainedModel> {
    let bouts = history.bouts();
    if bouts.is_empty() {
        return Err(MlError::NoTrainingData);
    }
    progress(TrainingStage::BuildingDataset {
        fights: bouts.len(),
    });
    let (train_set, test_set) = Dataset::from_bouts(bouts).split_at(config.test_cutoff);
    if train_set.is_empty() {
        return Err(MlError::EmptyTrainingSet(config.test_cutoff));
    }
    if test_set.is_empty() {
        return Err(MlError::EmptyTestSet(config.test_cutoff));
    }

    let fitted: Vec<Classifier> = ModelKind::ALL
        .into_iter()
        .map(|kind| {
            progress(TrainingStage::Fitting(kind));
            Classifier::fit(kind, &train_set)
        })
        .collect();

    progress(TrainingStage::Evaluating);
    let candidates: Vec<CandidateScores> = fitted
        .iter()
        .map(|c| CandidateScores {
            kind: c.kind(),
            scores: Scores::compute(test_set.labels(), &c.predict_all(test_set.rows())),
        })
        .collect();
    let best_index = candidates
        .iter()
        .enumerate()
        .min_by(|(_, x), (_, y)| x.scores.log_loss.total_cmp(&y.scores.log_loss))
        .map(|(i, _)| i)
        .expect("at least one candidate");

    let (method_prior, method_grade) = fit_method_prior(bouts, config);
    let report = TrainingReport {
        test_cutoff: config.test_cutoff,
        n_train: train_set.len(),
        n_test: test_set.len(),
        best: candidates[best_index].kind,
        candidates,
        baselines: Baselines::compute(test_set.rows(), test_set.labels()),
        method: method_grade,
    };
    let classifier = fitted.into_iter().nth(best_index).expect("index in range");
    Ok(TrainedModel {
        classifier,
        method_prior,
        report,
    })
}

/// Estimates the method base rate on training-period fights and grades the
/// conditional method model on test-period fights.
fn fit_method_prior(
    bouts: &[HistoricalBout],
    config: &TrainingConfig,
) -> (MethodPrior, MethodGrade) {
    let (train, test): (Vec<&HistoricalBout>, Vec<&HistoricalBout>) = bouts
        .iter()
        .partition(|hb| hb.bout.date < config.test_cutoff);
    let prior = MethodPrior::estimate(
        train.iter().filter_map(|hb| hb.bout.method),
        config.method_kappa,
    );
    let samples: Vec<MethodSample> = test
        .iter()
        .filter_map(|hb| {
            hb.bout.method.map(|actual| MethodSample {
                winner_wins: hb.winner.methods.wins,
                loser_losses: hb.loser.methods.losses,
                actual,
            })
        })
        .collect();
    (prior, prior.grade(&samples))
}
