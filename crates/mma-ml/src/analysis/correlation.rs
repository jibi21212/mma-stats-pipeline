//! Pairwise feature correlations over the style matrix.

use std::fmt;

use super::style::{N_STYLE, STYLE_FEATURES, StyleMatrix};
use crate::stats;

/// Which correlation coefficient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrelationMethod {
    /// Linear (Pearson's r).
    Pearson,
    /// Monotonic (Spearman's rho: Pearson over average ranks).
    Spearman,
}

impl CorrelationMethod {
    /// Lower-case name, as written to CSV.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pearson => "pearson",
            Self::Spearman => "spearman",
        }
    }
}

impl fmt::Display for CorrelationMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A full feature-by-feature correlation matrix. A cell is `None` when
/// either feature is constant (the coefficient is undefined).
#[derive(Debug, Clone, PartialEq)]
pub struct CorrelationMatrix {
    method: CorrelationMethod,
    cells: [[Option<f64>; N_STYLE]; N_STYLE],
}

impl CorrelationMatrix {
    /// Correlates every pair of style features.
    pub fn compute(matrix: &StyleMatrix, method: CorrelationMethod) -> Self {
        let columns: Vec<Vec<f64>> = (0..N_STYLE)
            .map(|f| {
                let column = matrix.column(f);
                match method {
                    CorrelationMethod::Pearson => column,
                    CorrelationMethod::Spearman => stats::average_ranks(&column),
                }
            })
            .collect();
        let mut cells = [[None; N_STYLE]; N_STYLE];
        for i in 0..N_STYLE {
            for j in i..N_STYLE {
                let r = stats::pearson(&columns[i], &columns[j]);
                cells[i][j] = r;
                cells[j][i] = r;
            }
        }
        Self { method, cells }
    }

    /// Which coefficient this is.
    pub fn method(&self) -> CorrelationMethod {
        self.method
    }

    /// The coefficient between features `i` and `j`.
    pub fn get(&self, i: usize, j: usize) -> Option<f64> {
        self.cells[i][j]
    }

    /// The `n` most strongly correlated distinct feature pairs, by absolute
    /// value, ties kept in column order.
    pub fn strongest_pairs(&self, n: usize) -> Vec<CorrelatedPair> {
        let mut pairs: Vec<CorrelatedPair> = (0..N_STYLE)
            .flat_map(|i| (i + 1..N_STYLE).map(move |j| (i, j)))
            .filter_map(|(i, j)| {
                self.cells[i][j].map(|correlation| CorrelatedPair {
                    feature_a: STYLE_FEATURES[i].name,
                    feature_b: STYLE_FEATURES[j].name,
                    correlation,
                    method: self.method,
                })
            })
            .collect();
        pairs.sort_by(|a, b| b.correlation.abs().total_cmp(&a.correlation.abs()));
        pairs.truncate(n);
        pairs
    }
}

/// Two features and how strongly they move together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CorrelatedPair {
    /// The earlier feature in column order.
    pub feature_a: &'static str,
    /// The later feature in column order.
    pub feature_b: &'static str,
    /// The coefficient, in `-1..=1`.
    pub correlation: f64,
    /// Which coefficient.
    pub method: CorrelationMethod,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::style::StyleRow;

    fn matrix() -> StyleMatrix {
        // Feature 0 = t, feature 1 = t^3 (monotonic, not linear),
        // feature 2 = -2t (perfectly anti-correlated), the rest constant.
        let rows: Vec<StyleRow> = (1..=5)
            .map(|t| {
                let t = f64::from(t);
                let mut row = [7.0; N_STYLE];
                row[0] = t;
                row[1] = t.powi(3);
                row[2] = -2.0 * t;
                row
            })
            .collect();
        StyleMatrix::from_rows((0..5).map(|i| i.to_string()).collect(), rows)
    }

    #[test]
    fn spearman_sees_monotonic_links_pearson_understates() {
        let m = matrix();
        let pearson = CorrelationMatrix::compute(&m, CorrelationMethod::Pearson);
        let spearman = CorrelationMatrix::compute(&m, CorrelationMethod::Spearman);
        assert!((spearman.get(0, 1).unwrap() - 1.0).abs() < 1e-12);
        assert!(pearson.get(0, 1).unwrap() < 0.99);
        assert!((pearson.get(0, 2).unwrap() + 1.0).abs() < 1e-12);
        assert_eq!(pearson.get(0, 3), None, "constant feature");
    }

    #[test]
    fn strongest_pairs_rank_by_magnitude() {
        let pairs =
            CorrelationMatrix::compute(&matrix(), CorrelationMethod::Pearson).strongest_pairs(2);
        assert_eq!(pairs.len(), 2);
        assert_eq!((pairs[0].feature_a, pairs[0].feature_b), ("slpm", "sapm"));
        assert!((pairs[0].correlation + 1.0).abs() < 1e-12);
        assert!(pairs[1].correlation.abs() <= pairs[0].correlation.abs());
    }
}
