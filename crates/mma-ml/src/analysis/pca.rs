//! Principal component analysis by eigendecomposition of the covariance.

use nalgebra::{DMatrix, SymmetricEigen};

/// A fitted PCA: every component, strongest first.
#[derive(Debug, Clone, PartialEq)]
pub struct Pca {
    mean: Vec<f64>,
    /// Unit-length principal axes, one per input dimension.
    components: Vec<Vec<f64>>,
    /// Share of the total variance each component explains.
    explained_ratio: Vec<f64>,
}

impl Pca {
    /// Fits all components to `points` (at least one point, equal lengths).
    pub fn fit(points: &[Vec<f64>]) -> Self {
        let n = points.len();
        let dims = points.first().map_or(0, Vec::len);
        let mean: Vec<f64> = (0..dims)
            .map(|d| points.iter().map(|p| p[d]).sum::<f64>() / n as f64)
            .collect();
        let centred = DMatrix::from_fn(n, dims, |r, c| points[r][c] - mean[c]);
        let covariance = centred.transpose() * &centred;

        let eigen = SymmetricEigen::new(covariance);
        let mut order: Vec<usize> = (0..dims).collect();
        order.sort_by(|&a, &b| eigen.eigenvalues[b].total_cmp(&eigen.eigenvalues[a]));
        let variances: Vec<f64> = order
            .iter()
            .map(|&i| eigen.eigenvalues[i].max(0.0))
            .collect();
        let total: f64 = variances.iter().sum();
        let explained_ratio = variances
            .iter()
            .map(|v| if total > 0.0 { v / total } else { 0.0 })
            .collect();
        let components = order
            .iter()
            .map(|&i| oriented(eigen.eigenvectors.column(i).iter().copied().collect()))
            .collect();
        Self {
            mean,
            components,
            explained_ratio,
        }
    }

    /// Share of variance explained by each component, strongest first.
    pub fn explained_ratio(&self) -> &[f64] {
        &self.explained_ratio
    }

    /// The fewest leading components whose cumulative explained variance
    /// exceeds `target` (a fraction; capped at every component).
    pub fn components_for(&self, target: f64) -> usize {
        let mut cumulative = 0.0;
        for (i, ratio) in self.explained_ratio.iter().enumerate() {
            cumulative += ratio;
            if cumulative > target {
                return i + 1;
            }
        }
        self.explained_ratio.len().max(1)
    }

    /// Total variance explained by the first `n` components.
    pub fn explained_by(&self, n: usize) -> f64 {
        self.explained_ratio.iter().take(n).sum()
    }

    /// Coordinates of `points` on the first `n` components.
    pub fn project(&self, points: &[Vec<f64>], n: usize) -> Vec<Vec<f64>> {
        points
            .iter()
            .map(|p| {
                self.components[..n.min(self.components.len())]
                    .iter()
                    .map(|axis| {
                        axis.iter()
                            .zip(p.iter().zip(&self.mean))
                            .map(|(a, (x, m))| a * (x - m))
                            .sum()
                    })
                    .collect()
            })
            .collect()
    }
}

/// An eigenvector's sign is arbitrary; fix it so the entry of largest
/// magnitude is positive, making projections reproducible.
fn oriented(mut axis: Vec<f64>) -> Vec<f64> {
    let dominant = axis
        .iter()
        .copied()
        .max_by(|a, b| a.abs().total_cmp(&b.abs()))
        .unwrap_or(0.0);
    if dominant < 0.0 {
        axis.iter_mut().for_each(|v| *v = -*v);
    }
    axis
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_axis_of_a_line() {
        // Points on y = 2x: one component explains everything.
        let points: Vec<Vec<f64>> = (0..5)
            .map(|i| vec![f64::from(i), 2.0 * f64::from(i)])
            .collect();
        let pca = Pca::fit(&points);
        assert!((pca.explained_ratio()[0] - 1.0).abs() < 1e-12);
        assert_eq!(pca.components_for(0.95), 1);
        let projected = pca.project(&points, 1);
        // Distance from the mean (2, 4) along the unit axis (1, 2)/sqrt(5).
        let expected = [-2.0, -1.0, 0.0, 1.0, 2.0].map(|t: f64| t * 5f64.sqrt());
        for (p, e) in projected.iter().zip(expected) {
            assert!((p[0] - e).abs() < 1e-9, "{p:?} vs {e}");
        }
    }

    #[test]
    fn variance_shares_match_independent_axes() {
        // x spread 4x wider than y and uncorrelated: variance ratio 16:1.
        let points = vec![
            vec![4.0, 0.0],
            vec![-4.0, 0.0],
            vec![0.0, 1.0],
            vec![0.0, -1.0],
        ];
        let pca = Pca::fit(&points);
        assert!((pca.explained_ratio()[0] - 16.0 / 17.0).abs() < 1e-12);
        assert_eq!(pca.components_for(0.95), 2);
        assert_eq!(pca.components_for(0.9), 1);
    }
}
