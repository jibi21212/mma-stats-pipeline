//! Choosing the best split of a node from its feature histograms.

use super::bins::Bin;
use super::histogram::{GradientSums, Histogram};

/// Limits a split must respect.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitRules {
    /// Minimum rows on each side.
    pub min_samples_leaf: usize,
    /// Minimum Hessian sum on each side (guards near-pure children).
    pub min_hessian: f64,
    /// L2 penalty on leaf values.
    pub l2: f64,
}

/// A chosen split: rows whose `feature` bin is `<= bin` go left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Split {
    /// Feature (column) index.
    pub feature: usize,
    /// Last bin that goes left.
    pub bin: Bin,
    /// Reduction in the regularised objective.
    pub gain: f64,
}

impl SplitRules {
    /// The regularised objective reduction a leaf with these sums achieves
    /// (up to a constant factor of one half).
    pub fn leaf_score(&self, sums: GradientSums) -> f64 {
        sums.gradient * sums.gradient / (sums.hessian + self.l2)
    }

    /// The optimal (unscaled) value of a leaf with these sums.
    pub fn leaf_value(&self, sums: GradientSums) -> f64 {
        -sums.gradient / (sums.hessian + self.l2)
    }

    /// The best split over all features, or `None` when no split respects the
    /// rules and strictly improves the objective.
    pub fn best_split(&self, histograms: &[Histogram], node: GradientSums) -> Option<Split> {
        let parent = self.leaf_score(node);
        let mut best: Option<Split> = None;
        for (feature, histogram) in histograms.iter().enumerate() {
            let Some(candidate) = self.best_split_of_feature(feature, histogram, node, parent)
            else {
                continue;
            };
            if best.is_none_or(|b| candidate.gain > b.gain) {
                best = Some(candidate);
            }
        }
        best
    }

    fn best_split_of_feature(
        &self,
        feature: usize,
        histogram: &Histogram,
        node: GradientSums,
        parent_score: f64,
    ) -> Option<Split> {
        let bins = histogram.bins();
        let mut left = GradientSums::default();
        let mut best: Option<Split> = None;
        for (bin, sums) in bins.iter().enumerate().take(bins.len().saturating_sub(1)) {
            left = left.plus(*sums);
            let right = node.minus(left);
            if !self.admits(left) || !self.admits(right) {
                continue;
            }
            let gain = self.leaf_score(left) + self.leaf_score(right) - parent_score;
            if gain > 0.0 && best.is_none_or(|b| gain > b.gain) {
                best = Some(Split {
                    feature,
                    bin: Bin::try_from(bin).expect("bin index fits"),
                    gain,
                });
            }
        }
        best
    }

    fn admits(&self, side: GradientSums) -> bool {
        side.count >= self.min_samples_leaf && side.hessian >= self.min_hessian
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: SplitRules = SplitRules {
        min_samples_leaf: 1,
        min_hessian: 1e-3,
        l2: 0.0,
    };

    #[test]
    fn splits_where_gradients_change_sign() {
        // Bins 0-1 have negative gradients, bins 2-3 positive.
        let column = [0, 1, 2, 3];
        let g = [-1.0, -1.0, 1.0, 1.0];
        let h = [0.25; 4];
        let rows = [0, 1, 2, 3];
        let hist = Histogram::build(&column, &rows, &g, &h, 4);
        let node = GradientSums::over(&rows, &g, &h);
        let split = RULES.best_split(&[hist], node).unwrap();
        assert_eq!((split.feature, split.bin), (0, 1));
        assert!(split.gain > 0.0);
    }

    #[test]
    fn respects_min_samples_leaf() {
        let column = [0, 1];
        let g = [-1.0, 1.0];
        let h = [0.25; 2];
        let hist = Histogram::build(&column, &[0, 1], &g, &h, 2);
        let node = GradientSums::over(&[0, 1], &g, &h);
        let strict = SplitRules {
            min_samples_leaf: 2,
            ..RULES
        };
        assert!(strict.best_split(&[hist], node).is_none());
    }
}
