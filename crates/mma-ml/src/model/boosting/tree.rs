//! A single regression tree fitted to loss gradients.

use serde::{Deserialize, Serialize};

use super::bins::{BinMapper, BinnedColumns};
use super::histogram::{GradientSums, Histogram};
use super::split::SplitRules;
use crate::features::{FeatureRow, N_FEATURES};

/// How a tree is grown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeRules {
    /// Maximum depth (the root is depth 0).
    pub max_depth: usize,
    /// Split constraints.
    pub split: SplitRules,
    /// Shrinkage applied to every leaf value.
    pub learning_rate: f64,
}

/// A tree node, stored in a flat vector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Node {
    /// A terminal node contributing `value` to the raw score.
    Leaf {
        /// Raw-score contribution.
        value: f64,
    },
    /// An internal node: rows with `row[feature] <= threshold` go left.
    Split {
        /// Feature index.
        feature: usize,
        /// Real-valued threshold.
        threshold: f64,
        /// Index of the left child.
        left: usize,
        /// Index of the right child.
        right: usize,
    },
}

/// A fitted regression tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    nodes: Vec<Node>,
}

/// The data a tree is grown on.
pub struct GrowingData<'a> {
    /// Bin thresholds (to turn bin splits into real thresholds).
    pub mapper: &'a BinMapper,
    /// The binned training rows.
    pub binned: &'a BinnedColumns,
    /// Per-row loss gradients.
    pub gradients: &'a [f64],
    /// Per-row loss Hessians.
    pub hessians: &'a [f64],
}

impl Tree {
    /// Grows a tree on `rows` of the training data.
    pub fn grow(data: &GrowingData<'_>, rows: Vec<usize>, rules: &TreeRules) -> Self {
        let mut tree = Self { nodes: Vec::new() };
        tree.grow_node(data, rows, 0, rules);
        tree
    }

    /// Whether the tree is a single leaf (it could not split the root).
    pub fn is_stump(&self) -> bool {
        self.nodes.len() == 1
    }

    /// The raw-score contribution for one row.
    pub fn predict(&self, row: &FeatureRow) -> f64 {
        let mut index = 0;
        loop {
            match self.nodes[index] {
                Node::Leaf { value } => return value,
                Node::Split {
                    feature,
                    threshold,
                    left,
                    right,
                } => {
                    index = if row[feature] <= threshold {
                        left
                    } else {
                        right
                    }
                }
            }
        }
    }

    /// Grows the subtree for `rows` and returns its root index.
    fn grow_node(
        &mut self,
        data: &GrowingData<'_>,
        rows: Vec<usize>,
        depth: usize,
        rules: &TreeRules,
    ) -> usize {
        let index = self.nodes.len();
        let sums = GradientSums::over(&rows, data.gradients, data.hessians);
        self.nodes.push(Node::Leaf {
            value: rules.learning_rate * rules.split.leaf_value(sums),
        });
        if depth >= rules.max_depth {
            return index;
        }

        let histograms: Vec<Histogram> = (0..N_FEATURES)
            .map(|f| {
                let column = data.binned.column(f);
                Histogram::build(
                    column,
                    &rows,
                    data.gradients,
                    data.hessians,
                    data.mapper.n_bins(f),
                )
            })
            .collect();
        let Some(split) = rules.split.best_split(&histograms, sums) else {
            return index;
        };

        let column = data.binned.column(split.feature);
        let (left_rows, right_rows): (Vec<usize>, Vec<usize>) =
            rows.into_iter().partition(|&r| column[r] <= split.bin);
        let left = self.grow_node(data, left_rows, depth + 1, rules);
        let right = self.grow_node(data, right_rows, depth + 1, rules);
        self.nodes[index] = Node::Split {
            feature: split.feature,
            threshold: data.mapper.upper_edge(split.feature, split.bin),
            left,
            right,
        };
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_a_step_function() {
        let rows: Vec<FeatureRow> = (0..40)
            .map(|i| {
                let mut r = [0.0; N_FEATURES];
                r[2] = f64::from(i);
                r
            })
            .collect();
        // Rows 0..20 want a negative score, 20..40 positive.
        let gradients: Vec<f64> = (0..40).map(|i| if i < 20 { 0.5 } else { -0.5 }).collect();
        let hessians = vec![0.25; 40];
        let mapper = BinMapper::fit(&rows);
        let binned = mapper.bin_all(&rows);
        let data = GrowingData {
            mapper: &mapper,
            binned: &binned,
            gradients: &gradients,
            hessians: &hessians,
        };
        let rules = TreeRules {
            max_depth: 1,
            split: SplitRules {
                min_samples_leaf: 5,
                min_hessian: 1e-3,
                l2: 0.0,
            },
            learning_rate: 1.0,
        };
        let tree = Tree::grow(&data, (0..40).collect(), &rules);
        assert!(!tree.is_stump());
        assert_eq!(tree.predict(&rows[0]), -2.0);
        assert_eq!(tree.predict(&rows[39]), 2.0);
        assert!(
            matches!(tree.nodes[0], Node::Split { feature: 2, threshold, .. } if threshold == 19.5)
        );
    }
}
