//! Column-wise preprocessing fitted on the training rows only.

use serde::{Deserialize, Serialize};

use crate::features::{FeatureRow, N_FEATURES};
use crate::stats;

/// Replaces missing (`NaN`) values with the training median of the column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MedianImputer {
    medians: [f64; N_FEATURES],
}

impl MedianImputer {
    /// Learns each column's median, ignoring missing values. A column with no
    /// observed values gets `0.0` (a constant, so it carries no signal).
    pub fn fit(rows: &[FeatureRow]) -> Self {
        let mut medians = [0.0; N_FEATURES];
        for (col, median) in medians.iter_mut().enumerate() {
            let observed: Vec<f64> = rows
                .iter()
                .map(|r| r[col])
                .filter(|v| !v.is_nan())
                .collect();
            *median = stats::median(&observed).unwrap_or(0.0);
        }
        Self { medians }
    }

    /// The row with missing values filled in.
    pub fn transform(&self, row: &FeatureRow) -> FeatureRow {
        std::array::from_fn(|i| {
            if row[i].is_nan() {
                self.medians[i]
            } else {
                row[i]
            }
        })
    }

    /// Transforms every row.
    pub fn transform_all(&self, rows: &[FeatureRow]) -> Vec<FeatureRow> {
        rows.iter().map(|r| self.transform(r)).collect()
    }
}

/// Centres each column on its training mean and divides by its standard
/// deviation (population, `ddof = 0`). Constant columns are only centred.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StandardScaler {
    means: [f64; N_FEATURES],
    scales: [f64; N_FEATURES],
}

impl StandardScaler {
    /// Learns the per-column mean and scale.
    pub fn fit(rows: &[FeatureRow]) -> Self {
        let mut means = [0.0; N_FEATURES];
        let mut scales = [1.0; N_FEATURES];
        for col in 0..N_FEATURES {
            let column: Vec<f64> = rows.iter().map(|r| r[col]).collect();
            means[col] = stats::mean(&column).unwrap_or(0.0);
            let std = stats::population_std(&column).unwrap_or(0.0);
            scales[col] = if std > 0.0 { std } else { 1.0 };
        }
        Self { means, scales }
    }

    /// The standardised row.
    pub fn transform(&self, row: &FeatureRow) -> FeatureRow {
        std::array::from_fn(|i| (row[i] - self.means[i]) / self.scales[i])
    }

    /// Transforms every row.
    pub fn transform_all(&self, rows: &[FeatureRow]) -> Vec<FeatureRow> {
        rows.iter().map(|r| self.transform(r)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(first: f64, second: f64) -> FeatureRow {
        let mut r = [5.0; N_FEATURES];
        r[0] = first;
        r[1] = second;
        r
    }

    #[test]
    fn imputer_fills_missing_values_with_the_median() {
        let rows = [
            row(1.0, f64::NAN),
            row(3.0, f64::NAN),
            row(f64::NAN, f64::NAN),
            row(10.0, f64::NAN),
        ];
        let imputer = MedianImputer::fit(&rows);
        let filled = imputer.transform(&rows[2]);
        assert_eq!(filled[0], 3.0);
        assert_eq!(filled[1], 0.0, "all-missing column falls back to zero");
        assert_eq!(filled[2], 5.0);
    }

    #[test]
    fn scaler_standardises_and_leaves_constants_centred() {
        let rows = [row(1.0, 2.0), row(3.0, 2.0)];
        let scaler = StandardScaler::fit(&rows);
        let z = scaler.transform_all(&rows);
        assert_eq!((z[0][0], z[1][0]), (-1.0, 1.0));
        assert_eq!(z[0][1], 0.0);
    }
}
