//! Hold-out metrics for binary probability forecasts.

use serde::{Deserialize, Serialize};

use crate::features::{ELO_DIFF, EXPERIENCE_DIFF, FeatureRow};

/// Probabilities are clipped to `[EPS, 1 - EPS]` before taking logs.
const EPS: f64 = f64::EPSILON;

/// How good a set of probability forecasts is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Scores {
    /// Share of rows where `p >= 0.5` matches the label.
    pub accuracy: f64,
    /// Mean negative log-likelihood (lower is better).
    pub log_loss: f64,
    /// Mean squared error of the probability (lower is better).
    pub brier: f64,
}

impl Scores {
    /// Scores forecasts `probs` against 0/1 `labels`.
    pub fn compute(labels: &[f64], probs: &[f64]) -> Self {
        Self {
            accuracy: accuracy(labels, probs),
            log_loss: log_loss(labels, probs),
            brier: brier(labels, probs),
        }
    }
}

/// Share of correct `p >= 0.5` calls (`NaN` for no rows).
pub fn accuracy(labels: &[f64], probs: &[f64]) -> f64 {
    mean_over(labels, probs, |y, p| {
        f64::from(u8::from((p >= 0.5) == (y >= 0.5)))
    })
}

/// Mean binary log-loss with probabilities clipped away from 0 and 1.
pub fn log_loss(labels: &[f64], probs: &[f64]) -> f64 {
    mean_over(labels, probs, |y, p| {
        let p = p.clamp(EPS, 1.0 - EPS);
        -(y * p.ln() + (1.0 - y) * (1.0 - p).ln())
    })
}

/// Mean squared error of the probabilities.
pub fn brier(labels: &[f64], probs: &[f64]) -> f64 {
    mean_over(labels, probs, |y, p| (p - y).powi(2))
}

fn mean_over(labels: &[f64], probs: &[f64], f: impl Fn(f64, f64) -> f64) -> f64 {
    assert_eq!(labels.len(), probs.len(), "one probability per label");
    if labels.is_empty() {
        return f64::NAN;
    }
    labels
        .iter()
        .zip(probs)
        .map(|(&y, &p)| f(y, p))
        .sum::<f64>()
        / labels.len() as f64
}

/// Accuracy of simple rules that need no model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Baselines {
    /// Pick whoever has the higher Elo (ties count half).
    pub higher_elo: f64,
    /// Pick whoever has more prior fights (ties count half).
    pub more_experienced: f64,
    /// Always pick fighter A (the share of rows labelled 1).
    pub base_rate: f64,
}

impl Baselines {
    /// Evaluates the baselines on raw (unimputed) test rows.
    pub fn compute(rows: &[FeatureRow], labels: &[f64]) -> Self {
        Self {
            higher_elo: pick_larger_accuracy(rows, labels, ELO_DIFF),
            more_experienced: pick_larger_accuracy(rows, labels, EXPERIENCE_DIFF),
            base_rate: crate::stats::mean(labels).unwrap_or(f64::NAN),
        }
    }
}

/// Accuracy of "A wins when `row[column] > 0`", scoring ties as half right.
fn pick_larger_accuracy(rows: &[FeatureRow], labels: &[f64], column: usize) -> f64 {
    if rows.is_empty() {
        return f64::NAN;
    }
    let total: f64 = rows
        .iter()
        .zip(labels)
        .map(|(row, &y)| {
            let diff = row[column];
            if diff == 0.0 {
                0.5
            } else {
                f64::from(u8::from((diff > 0.0) == (y >= 0.5)))
            }
        })
        .sum();
    total / rows.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::N_FEATURES;

    #[test]
    fn scores_match_hand_computed_values() {
        // Worked example: labels [1, 0], forecasts [0.8, 0.4].
        let s = Scores::compute(&[1.0, 0.0], &[0.8, 0.4]);
        assert_eq!(s.accuracy, 1.0);
        assert!((s.log_loss - (-(0.8f64.ln()) - 0.6f64.ln()) / 2.0).abs() < 1e-12);
        assert!((s.brier - (0.04 + 0.16) / 2.0).abs() < 1e-12);
    }

    #[test]
    fn log_loss_survives_certain_wrong_answers() {
        assert!(log_loss(&[1.0], &[0.0]).is_finite());
    }

    #[test]
    fn baselines_score_ties_as_half() {
        let row = |elo: f64| {
            let mut r = [0.0; N_FEATURES];
            r[ELO_DIFF] = elo;
            r
        };
        let rows = [row(50.0), row(-20.0), row(0.0), row(10.0)];
        let labels = [1.0, 1.0, 0.0, 1.0];
        let b = Baselines::compute(&rows, &labels);
        assert_eq!(b.higher_elo, 2.5 / 4.0);
        assert_eq!(b.more_experienced, 0.5, "every experience diff is a tie");
        assert_eq!(b.base_rate, 0.75);
    }
}
