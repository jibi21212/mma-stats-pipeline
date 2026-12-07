//! Quantising continuous features into at most [`MAX_BINS`] ordered bins.
//!
//! Tree growth only ever compares bin indices, so finding a split is a scan
//! over a small histogram instead of a sort of every value.

use crate::features::{FeatureRow, N_FEATURES};
use crate::stats;

/// Maximum number of bins per feature (bin indices fit in a `u8`).
pub const MAX_BINS: usize = 255;

/// A bin index.
pub type Bin = u8;

/// Per-feature thresholds: a value `x` falls in bin `b` when
/// `thresholds[b - 1] < x <= thresholds[b]`.
#[derive(Debug, Clone, PartialEq)]
pub struct BinMapper {
    thresholds: Vec<Vec<f64>>,
}

impl BinMapper {
    /// Learns thresholds from the training rows.
    ///
    /// With few distinct values every gap gets a threshold (at its midpoint);
    /// otherwise thresholds sit at evenly spaced percentiles.
    pub fn fit(rows: &[FeatureRow]) -> Self {
        let thresholds = (0..N_FEATURES)
            .map(|col| {
                let column: Vec<f64> = rows.iter().map(|r| r[col]).collect();
                column_thresholds(&column)
            })
            .collect();
        Self { thresholds }
    }

    /// Number of bins used by `feature`.
    pub fn n_bins(&self, feature: usize) -> usize {
        self.thresholds[feature].len() + 1
    }

    /// The real-valued upper edge of `bin` (inclusive) for `feature`.
    pub fn upper_edge(&self, feature: usize, bin: Bin) -> f64 {
        self.thresholds[feature][usize::from(bin)]
    }

    /// The bin `value` falls into.
    pub fn bin_of(&self, feature: usize, value: f64) -> Bin {
        let bin = self.thresholds[feature].partition_point(|&t| t < value);
        Bin::try_from(bin).expect("at most MAX_BINS bins")
    }

    /// Bins every row, column by column.
    pub fn bin_all(&self, rows: &[FeatureRow]) -> BinnedColumns {
        let columns = (0..N_FEATURES)
            .map(|col| rows.iter().map(|r| self.bin_of(col, r[col])).collect())
            .collect();
        BinnedColumns { columns }
    }
}

fn column_thresholds(column: &[f64]) -> Vec<f64> {
    let sorted = stats::sorted(column);
    let mut distinct = sorted.clone();
    distinct.dedup();
    if distinct.len() <= MAX_BINS {
        return distinct.windows(2).map(|w| (w[0] + w[1]) / 2.0).collect();
    }
    let mut edges: Vec<f64> = (1..MAX_BINS)
        .filter_map(|i| midpoint_percentile(&sorted, i as f64 / MAX_BINS as f64))
        .collect();
    edges.dedup();
    edges
}

/// NumPy's `percentile(..., method="midpoint")`: the mean of the two closest
/// ranks.
fn midpoint_percentile(sorted: &[f64], q: f64) -> Option<f64> {
    let rank = q * (sorted.len().checked_sub(1)?) as f64;
    Some((sorted[rank.floor() as usize] + sorted[rank.ceil() as usize]) / 2.0)
}

/// The training matrix in bin space, stored column-major for fast
/// per-feature histogram building.
#[derive(Debug, Clone, PartialEq)]
pub struct BinnedColumns {
    columns: Vec<Vec<Bin>>,
}

impl BinnedColumns {
    /// The bins of one feature, indexed by row.
    pub fn column(&self, feature: usize) -> &[Bin] {
        &self.columns[feature]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(values: &[f64]) -> Vec<FeatureRow> {
        values
            .iter()
            .map(|&v| {
                let mut r = [0.0; N_FEATURES];
                r[0] = v;
                r
            })
            .collect()
    }

    #[test]
    fn few_distinct_values_split_at_midpoints() {
        let mapper = BinMapper::fit(&rows(&[3.0, 1.0, 2.0, 2.0]));
        assert_eq!(mapper.thresholds[0], [1.5, 2.5]);
        assert_eq!(mapper.n_bins(0), 3);
        assert_eq!(mapper.n_bins(1), 1, "constant column has a single bin");
        assert_eq!(
            [0.0, 1.0, 1.5, 2.0, 9.0].map(|v| mapper.bin_of(0, v)),
            [0, 0, 0, 1, 2]
        );
    }

    #[test]
    fn many_distinct_values_are_capped() {
        let values: Vec<f64> = (0..10_000).map(f64::from).collect();
        let mapper = BinMapper::fit(&rows(&values));
        assert!(mapper.n_bins(0) <= MAX_BINS);
        assert!(mapper.n_bins(0) > 200);
        assert_eq!(usize::from(mapper.bin_of(0, 1e9)), mapper.n_bins(0) - 1);
    }

    #[test]
    fn binning_is_monotone() {
        let values: Vec<f64> = (0..1000).map(|i| f64::from(i).sqrt()).collect();
        let mapper = BinMapper::fit(&rows(&values));
        let binned = mapper.bin_all(&rows(&values));
        assert!(binned.column(0).windows(2).all(|w| w[0] <= w[1]));
    }
}
