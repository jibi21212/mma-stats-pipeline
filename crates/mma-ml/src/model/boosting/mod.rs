//! Histogram-based gradient-boosted trees for binary log-loss.
//!
//! The same algorithm family as LightGBM / scikit-learn's
//! `HistGradientBoostingClassifier`: features are quantised into bins once,
//! then each boosting round fits a shallow tree to the loss gradients using
//! per-bin gradient sums.

mod bins;
mod histogram;
mod split;
mod tree;

use rand::SeedableRng;
use rand::seq::SliceRandom;
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

use crate::features::FeatureRow;
use crate::stats::sigmoid;
use bins::BinMapper;
use split::SplitRules;
use tree::{GrowingData, Tree, TreeRules};

/// Training hyper-parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoostingParams {
    /// Maximum boosting rounds.
    pub max_iterations: usize,
    /// Shrinkage applied to each tree.
    pub learning_rate: f64,
    /// Maximum tree depth.
    pub max_depth: usize,
    /// Minimum rows per leaf.
    pub min_samples_leaf: usize,
    /// L2 penalty on leaf values.
    pub l2: f64,
    /// Validation-based early stopping.
    pub early_stopping: EarlyStopping,
}

impl Default for BoostingParams {
    fn default() -> Self {
        Self {
            max_iterations: 300,
            learning_rate: 0.05,
            max_depth: 3,
            min_samples_leaf: 20,
            l2: 1.0,
            early_stopping: EarlyStopping::default(),
        }
    }
}

/// Stops boosting once a held-out slice of the training data stops improving.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EarlyStopping {
    /// Only enabled when the training set has more rows than this.
    pub min_rows: usize,
    /// Fraction of groups held out for validation.
    pub validation_fraction: f64,
    /// Rounds without improvement before stopping.
    pub patience: usize,
    /// Minimum loss decrease that counts as improvement.
    pub tolerance: f64,
    /// Seed for the validation split.
    pub seed: u64,
}

impl Default for EarlyStopping {
    fn default() -> Self {
        Self {
            min_rows: 10_000,
            validation_fraction: 0.1,
            patience: 10,
            tolerance: 1e-7,
            seed: 0,
        }
    }
}

const MIN_HESSIAN_TO_SPLIT: f64 = 1e-3;
const PROBABILITY_CLIP: f64 = 1e-15;

/// A fitted boosted ensemble.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradientBoosting {
    baseline: f64,
    trees: Vec<Tree>,
}

impl GradientBoosting {
    /// Fits the ensemble to rows and 0/1 labels.
    ///
    /// `groups[i]` identifies the unit row `i` belongs to (e.g. its fight);
    /// rows of one group always land on the same side of the validation split,
    /// so mirrored rows of a fight cannot leak into validation.
    pub fn fit(
        rows: &[FeatureRow],
        labels: &[f64],
        groups: &[usize],
        params: &BoostingParams,
    ) -> Self {
        let split = ValidationSplit::new(groups, rows.len(), &params.early_stopping);
        let train_rows: Vec<FeatureRow> = split.train.iter().map(|&i| rows[i]).collect();
        let train_labels: Vec<f64> = split.train.iter().map(|&i| labels[i]).collect();
        let mut monitor = split
            .validation
            .map(|indices| ValidationMonitor::new(&indices, rows, labels, &params.early_stopping));

        let mapper = BinMapper::fit(&train_rows);
        let binned = mapper.bin_all(&train_rows);
        let rules = TreeRules {
            max_depth: params.max_depth,
            split: SplitRules {
                min_samples_leaf: params.min_samples_leaf,
                min_hessian: MIN_HESSIAN_TO_SPLIT,
                l2: params.l2,
            },
            learning_rate: params.learning_rate,
        };

        let mut model = Self {
            baseline: log_odds(&train_labels),
            trees: Vec::new(),
        };
        let mut raw = vec![model.baseline; train_rows.len()];
        if let Some(m) = monitor.as_mut() {
            m.start(model.baseline);
        }

        for _ in 0..params.max_iterations {
            let (gradients, hessians) = log_loss_derivatives(&raw, &train_labels);
            let data = GrowingData {
                mapper: &mapper,
                binned: &binned,
                gradients: &gradients,
                hessians: &hessians,
            };
            let tree = Tree::grow(&data, (0..train_rows.len()).collect(), &rules);
            let stump = tree.is_stump();
            for (score, row) in raw.iter_mut().zip(&train_rows) {
                *score += tree.predict(row);
            }
            let improving = monitor.as_mut().is_none_or(|m| m.record(&tree));
            model.trees.push(tree);
            if stump || !improving {
                break;
            }
        }
        model
    }

    /// `P(label = 1)` for one (imputed) row.
    pub fn predict_proba(&self, row: &FeatureRow) -> f64 {
        sigmoid(self.raw_score(row))
    }

    fn raw_score(&self, row: &FeatureRow) -> f64 {
        self.baseline + self.trees.iter().map(|t| t.predict(row)).sum::<f64>()
    }

    /// Number of boosting rounds actually performed.
    pub fn n_trees(&self) -> usize {
        self.trees.len()
    }
}

/// Log-odds of the mean label, the constant that minimises log-loss.
fn log_odds(labels: &[f64]) -> f64 {
    let mean = crate::stats::mean(labels)
        .unwrap_or(0.5)
        .clamp(PROBABILITY_CLIP, 1.0 - PROBABILITY_CLIP);
    (mean / (1.0 - mean)).ln()
}

/// Per-row first and second derivatives of log-loss w.r.t. the raw score.
fn log_loss_derivatives(raw: &[f64], labels: &[f64]) -> (Vec<f64>, Vec<f64>) {
    raw.iter()
        .zip(labels)
        .map(|(&z, &y)| {
            let p = sigmoid(z);
            (p - y, p * (1.0 - p))
        })
        .unzip()
}

/// Which rows train and (optionally) which validate.
struct ValidationSplit {
    train: Vec<usize>,
    validation: Option<Vec<usize>>,
}

impl ValidationSplit {
    fn new(groups: &[usize], n_rows: usize, rules: &EarlyStopping) -> Self {
        if n_rows <= rules.min_rows {
            return Self {
                train: (0..n_rows).collect(),
                validation: None,
            };
        }
        let mut ids: Vec<usize> = groups.to_vec();
        ids.sort_unstable();
        ids.dedup();
        ids.shuffle(&mut ChaCha8Rng::seed_from_u64(rules.seed));
        let n_held = ((ids.len() as f64) * rules.validation_fraction).ceil() as usize;
        let held: std::collections::HashSet<usize> = ids.into_iter().take(n_held).collect();
        let (validation, train) = (0..n_rows).partition(|&i| held.contains(&groups[i]));
        Self {
            train,
            validation: Some(validation),
        }
    }
}

/// Tracks validation loss and decides when boosting has stopped helping.
struct ValidationMonitor {
    rows: Vec<FeatureRow>,
    labels: Vec<f64>,
    raw: Vec<f64>,
    losses: Vec<f64>,
    patience: usize,
    tolerance: f64,
}

impl ValidationMonitor {
    fn new(indices: &[usize], rows: &[FeatureRow], labels: &[f64], rules: &EarlyStopping) -> Self {
        Self {
            rows: indices.iter().map(|&i| rows[i]).collect(),
            labels: indices.iter().map(|&i| labels[i]).collect(),
            raw: Vec::new(),
            losses: Vec::new(),
            patience: rules.patience,
            tolerance: rules.tolerance,
        }
    }

    fn start(&mut self, baseline: f64) {
        self.raw = vec![baseline; self.rows.len()];
        self.losses.push(self.loss());
    }

    /// Adds the tree's contribution; returns `false` once the last
    /// `patience` rounds all failed to beat the loss from just before them.
    fn record(&mut self, tree: &Tree) -> bool {
        for (score, row) in self.raw.iter_mut().zip(&self.rows) {
            *score += tree.predict(row);
        }
        self.losses.push(self.loss());
        let n = self.losses.len();
        if n <= self.patience {
            return true;
        }
        let reference = self.losses[n - self.patience - 1] - self.tolerance;
        self.losses[n - self.patience..]
            .iter()
            .any(|&l| l < reference)
    }

    fn loss(&self) -> f64 {
        let probs: Vec<f64> = self.raw.iter().map(|&z| sigmoid(z)).collect();
        crate::evaluation::log_loss(&self.labels, &probs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::N_FEATURES;
    use rand::Rng;

    fn synthetic(n: usize, seed: u64) -> (Vec<FeatureRow>, Vec<f64>) {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        let mut rows = Vec::with_capacity(n);
        let mut labels = Vec::with_capacity(n);
        for _ in 0..n {
            let mut r = [0.0; N_FEATURES];
            for v in &mut r {
                *v = rng.random_range(-1.0..1.0);
            }
            // A non-linear rule: positive when x0 and x1 agree in sign.
            let p = if r[0] * r[1] > 0.0 { 0.9 } else { 0.1 };
            labels.push(if rng.random_bool(p) { 1.0 } else { 0.0 });
            rows.push(r);
        }
        (rows, labels)
    }

    #[test]
    fn learns_an_interaction_a_linear_model_cannot() {
        let (rows, labels) = synthetic(2000, 1);
        let groups: Vec<usize> = (0..rows.len()).collect();
        let model = GradientBoosting::fit(&rows, &labels, &groups, &BoostingParams::default());
        let mut agree = [0.0; N_FEATURES];
        agree[0] = 0.5;
        agree[1] = 0.5;
        let mut disagree = agree;
        disagree[1] = -0.5;
        assert!(model.predict_proba(&agree) > 0.7);
        assert!(model.predict_proba(&disagree) < 0.3);
        assert_eq!(model.n_trees(), 300, "no early stopping on small data");
    }

    #[test]
    fn constant_labels_give_the_base_rate() {
        let (rows, _) = synthetic(100, 2);
        let labels = vec![1.0; 100];
        let groups: Vec<usize> = (0..100).collect();
        let model = GradientBoosting::fit(&rows, &labels, &groups, &BoostingParams::default());
        assert!(model.predict_proba(&rows[0]) > 0.999);
    }

    #[test]
    fn early_stopping_holds_out_whole_groups_and_stops() {
        let (rows, labels) = synthetic(400, 3);
        let groups: Vec<usize> = (0..rows.len()).map(|i| i / 2).collect();
        let params = BoostingParams {
            max_iterations: 2000,
            learning_rate: 0.5,
            early_stopping: EarlyStopping {
                min_rows: 100,
                ..EarlyStopping::default()
            },
            ..BoostingParams::default()
        };
        let split = ValidationSplit::new(&groups, rows.len(), &params.early_stopping);
        let held = split.validation.unwrap();
        assert_eq!(held.len(), 40);
        assert!(
            held.chunks(2)
                .all(|pair| groups[pair[0]] == groups[pair[1]])
        );

        let model = GradientBoosting::fit(&rows, &labels, &groups, &params);
        assert!(model.n_trees() < 2000, "stopped after {}", model.n_trees());
    }
}
