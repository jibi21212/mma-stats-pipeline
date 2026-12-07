//! L2-regularised logistic regression, solved exactly by Newton's method.
//!
//! Minimises `C * sum(log_loss) + ||w||^2 / 2` with an unpenalised intercept,
//! the same objective as scikit-learn's `LogisticRegression(C=...)`. With a
//! handful of features the Hessian is tiny, so each Newton step is a direct
//! Cholesky solve and convergence takes a few iterations.

use nalgebra::{DMatrix, DVector};
use serde::{Deserialize, Serialize};

use crate::features::{FeatureRow, N_FEATURES};
use crate::stats::{sigmoid, softplus};

const MAX_ITERATIONS: usize = 100;
const GRADIENT_TOLERANCE: f64 = 1e-9;
const MAX_LINE_SEARCH_HALVINGS: usize = 30;

/// A fitted logistic-regression model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogisticRegression {
    weights: [f64; N_FEATURES],
    intercept: f64,
}

impl LogisticRegression {
    /// Fits the model to (already imputed and scaled) rows and 0/1 labels.
    ///
    /// `c` is the inverse regularisation strength (larger = weaker penalty).
    pub fn fit(rows: &[FeatureRow], labels: &[f64], c: f64) -> Self {
        let problem = Problem { rows, labels, c };
        let mut theta = DVector::zeros(N_FEATURES + 1);
        let mut loss = problem.loss(&theta);

        for _ in 0..MAX_ITERATIONS {
            let (gradient, hessian) = problem.gradient_and_hessian(&theta);
            if gradient.amax() < GRADIENT_TOLERANCE {
                break;
            }
            let Some(step) = hessian.cholesky().map(|chol| chol.solve(&gradient)) else {
                break;
            };
            // Newton steps are almost always accepted as-is; halving guards
            // against overshooting on badly scaled or separable data.
            let mut scale = 1.0;
            let mut improved = false;
            for _ in 0..MAX_LINE_SEARCH_HALVINGS {
                let candidate = &theta - &step * scale;
                let candidate_loss = problem.loss(&candidate);
                if candidate_loss <= loss {
                    theta = candidate;
                    loss = candidate_loss;
                    improved = true;
                    break;
                }
                scale /= 2.0;
            }
            if !improved {
                break;
            }
        }

        Self {
            weights: std::array::from_fn(|i| theta[i]),
            intercept: theta[N_FEATURES],
        }
    }

    /// `P(label = 1)` for one (imputed and scaled) row.
    pub fn predict_proba(&self, row: &FeatureRow) -> f64 {
        sigmoid(self.decision(row))
    }

    fn decision(&self, row: &FeatureRow) -> f64 {
        self.intercept
            + row
                .iter()
                .zip(&self.weights)
                .map(|(x, w)| x * w)
                .sum::<f64>()
    }
}

/// The optimisation problem: parameters are `[w_0 .. w_{d-1}, intercept]`.
struct Problem<'a> {
    rows: &'a [FeatureRow],
    labels: &'a [f64],
    c: f64,
}

impl Problem<'_> {
    fn margin(theta: &DVector<f64>, row: &FeatureRow) -> f64 {
        theta[N_FEATURES]
            + row
                .iter()
                .enumerate()
                .map(|(i, x)| x * theta[i])
                .sum::<f64>()
    }

    fn loss(&self, theta: &DVector<f64>) -> f64 {
        let data: f64 = self
            .rows
            .iter()
            .zip(self.labels)
            .map(|(row, &y)| {
                let z = Self::margin(theta, row);
                softplus(z) - y * z
            })
            .sum();
        let penalty: f64 = (0..N_FEATURES).map(|i| theta[i] * theta[i]).sum::<f64>() / 2.0;
        self.c * data + penalty
    }

    fn gradient_and_hessian(&self, theta: &DVector<f64>) -> (DVector<f64>, DMatrix<f64>) {
        let dim = N_FEATURES + 1;
        let mut gradient = DVector::zeros(dim);
        let mut hessian = DMatrix::zeros(dim, dim);
        let mut x = [0.0; N_FEATURES + 1];
        x[N_FEATURES] = 1.0;

        for (row, &y) in self.rows.iter().zip(self.labels) {
            x[..N_FEATURES].copy_from_slice(row);
            let p = sigmoid(Self::margin(theta, row));
            let residual = self.c * (p - y);
            let weight = self.c * p * (1.0 - p);
            for i in 0..dim {
                gradient[i] += residual * x[i];
                for j in 0..=i {
                    hessian[(i, j)] += weight * x[i] * x[j];
                }
            }
        }
        for i in 0..dim {
            for j in 0..i {
                hessian[(j, i)] = hessian[(i, j)];
            }
        }
        for i in 0..N_FEATURES {
            gradient[i] += theta[i];
            hessian[(i, i)] += 1.0;
        }
        // A whisker of ridge on the intercept keeps the Hessian positive
        // definite even when every prediction saturates.
        hessian[(N_FEATURES, N_FEATURES)] += 1e-12;
        (gradient, hessian)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(x0: f64) -> FeatureRow {
        let mut r = [0.0; N_FEATURES];
        r[0] = x0;
        r
    }

    #[test]
    fn learns_a_monotone_relationship() {
        let rows: Vec<_> = (-10..=10).map(|i| row(f64::from(i) / 5.0)).collect();
        let labels: Vec<_> = (-10..=10)
            .map(|i| if i > 0 || i == -3 { 1.0 } else { 0.0 })
            .collect();
        let model = LogisticRegression::fit(&rows, &labels, 1.0);
        assert!(model.weights[0] > 0.5);
        assert!(model.predict_proba(&row(2.0)) > 0.8);
        assert!(model.predict_proba(&row(-2.0)) < 0.2);
    }

    #[test]
    fn regularisation_keeps_separable_data_finite() {
        let rows = [row(-1.0), row(1.0)];
        let model = LogisticRegression::fit(&rows, &[0.0, 1.0], 1.0);
        assert!(model.weights[0].is_finite() && model.weights[0] < 10.0);
    }

    #[test]
    fn matches_a_hand_solved_optimum() {
        // With C = 1 and a free intercept the optimum satisfies
        // sum(p - y) = 0 and sum(x * (p - y)) + w = 0. For w = b = ln 3 the
        // probabilities are 0.9 at x = 1 and 0.5 at x = -1, so ten rows on
        // each side need label totals of 9 + ln(3) / 2 and 5 - ln(3) / 2.
        let ln3 = 3f64.ln();
        let mut rows = vec![row(1.0); 10];
        rows.extend(vec![row(-1.0); 10]);
        let mut labels = vec![1.0; 9];
        labels.push(ln3 / 2.0);
        labels.extend([1.0; 4]);
        labels.push(1.0 - ln3 / 2.0);
        labels.extend([0.0; 5]);

        let model = LogisticRegression::fit(&rows, &labels, 1.0);
        assert!(
            (model.weights[0] - ln3).abs() < 1e-8,
            "{}",
            model.weights[0]
        );
        assert!((model.intercept - ln3).abs() < 1e-8, "{}", model.intercept);
    }
}
