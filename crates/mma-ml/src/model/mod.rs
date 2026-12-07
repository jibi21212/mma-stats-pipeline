//! The two candidate classifiers and their preprocessing.

pub mod boosting;
pub mod logistic;
pub mod preprocess;

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::dataset::Dataset;
use crate::features::FeatureRow;
use boosting::{BoostingParams, GradientBoosting};
use logistic::LogisticRegression;
use preprocess::{MedianImputer, StandardScaler};

/// Inverse regularisation strength of the logistic model.
const LOGISTIC_C: f64 = 1.0;

/// Which algorithm a classifier uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    /// Median imputation, standardisation and L2 logistic regression.
    Logistic,
    /// Median imputation and histogram gradient-boosted trees.
    GradientBoosting,
}

impl ModelKind {
    /// Every candidate, in training order.
    pub const ALL: [ModelKind; 2] = [Self::Logistic, Self::GradientBoosting];

    /// Short display name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Logistic => "logistic",
            Self::GradientBoosting => "gradient_boosting",
        }
    }
}

impl fmt::Display for ModelKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A fitted classifier together with the preprocessing it was trained with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Classifier {
    /// See [`ModelKind::Logistic`].
    Logistic(Box<LogisticPipeline>),
    /// See [`ModelKind::GradientBoosting`].
    GradientBoosting(Box<BoostingPipeline>),
}

impl Classifier {
    /// Fits a classifier of the given kind on a training set.
    pub fn fit(kind: ModelKind, data: &Dataset) -> Self {
        match kind {
            ModelKind::Logistic => Self::Logistic(Box::new(LogisticPipeline::fit(data))),
            ModelKind::GradientBoosting => {
                Self::GradientBoosting(Box::new(BoostingPipeline::fit(data)))
            }
        }
    }

    /// Which algorithm this is.
    pub fn kind(&self) -> ModelKind {
        match self {
            Self::Logistic(_) => ModelKind::Logistic,
            Self::GradientBoosting(_) => ModelKind::GradientBoosting,
        }
    }

    /// `P(fighter A wins)` for one raw (possibly incomplete) feature row.
    pub fn predict_proba(&self, row: &FeatureRow) -> f64 {
        match self {
            Self::Logistic(p) => p.predict_proba(row),
            Self::GradientBoosting(p) => p.predict_proba(row),
        }
    }

    /// Probabilities for many rows.
    pub fn predict_all(&self, rows: &[FeatureRow]) -> Vec<f64> {
        rows.iter().map(|r| self.predict_proba(r)).collect()
    }

    /// The symmetric `P(A beats B)`: the average of the A-first estimate and
    /// one minus the B-first estimate, so swapping the fighters always gives
    /// exactly the complementary probability.
    pub fn symmetric_proba(&self, a_first: &FeatureRow, b_first: &FeatureRow) -> f64 {
        0.5 * (self.predict_proba(a_first) + 1.0 - self.predict_proba(b_first))
    }
}

/// Median imputation, standardisation and L2 logistic regression.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogisticPipeline {
    imputer: MedianImputer,
    scaler: StandardScaler,
    model: LogisticRegression,
}

impl LogisticPipeline {
    /// Fits every stage on the training rows.
    pub fn fit(data: &Dataset) -> Self {
        let imputer = MedianImputer::fit(data.rows());
        let imputed = imputer.transform_all(data.rows());
        let scaler = StandardScaler::fit(&imputed);
        let model =
            LogisticRegression::fit(&scaler.transform_all(&imputed), data.labels(), LOGISTIC_C);
        Self {
            imputer,
            scaler,
            model,
        }
    }

    /// `P(label = 1)` for one raw row.
    pub fn predict_proba(&self, row: &FeatureRow) -> f64 {
        self.model
            .predict_proba(&self.scaler.transform(&self.imputer.transform(row)))
    }
}

/// Median imputation and histogram gradient-boosted trees.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoostingPipeline {
    imputer: MedianImputer,
    model: GradientBoosting,
}

impl BoostingPipeline {
    /// Fits every stage on the training rows. Mirrored rows of one fight
    /// share a group, so early stopping never splits a fight.
    pub fn fit(data: &Dataset) -> Self {
        let imputer = MedianImputer::fit(data.rows());
        let imputed = imputer.transform_all(data.rows());
        let groups: Vec<usize> = (0..data.len()).map(Dataset::fight_of_row).collect();
        let model =
            GradientBoosting::fit(&imputed, data.labels(), &groups, &BoostingParams::default());
        Self { imputer, model }
    }

    /// `P(label = 1)` for one raw row.
    pub fn predict_proba(&self, row: &FeatureRow) -> f64 {
        self.model.predict_proba(&self.imputer.transform(row))
    }
}
