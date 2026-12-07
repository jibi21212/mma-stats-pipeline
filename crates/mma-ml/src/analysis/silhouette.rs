//! The silhouette score: how much closer points sit to their own cluster
//! than to the nearest other one.

use super::numeric::Condensed;

/// Mean silhouette over all points, given pairwise *Euclidean* distances.
///
/// For a point with mean intra-cluster distance `a` and mean distance `b` to
/// the nearest other cluster, `s = (b - a) / max(a, b)`; points alone in
/// their cluster score `0`. Returns `None` when fewer than two clusters are
/// populated, where the score is undefined.
pub fn silhouette_score(distances: &Condensed, labels: &[usize]) -> Option<f64> {
    let k = labels.iter().max().map_or(0, |m| m + 1);
    let mut sizes = vec![0usize; k];
    labels.iter().for_each(|&l| sizes[l] += 1);
    if sizes.iter().filter(|&&s| s > 0).count() < 2 {
        return None;
    }
    let n = labels.len();
    let mut total = 0.0;
    let mut sums = vec![0.0; k];
    for i in 0..n {
        sums.iter_mut().for_each(|s| *s = 0.0);
        for j in 0..n {
            sums[labels[j]] += distances.get(i, j);
        }
        let own = labels[i];
        if sizes[own] <= 1 {
            continue;
        }
        let a = sums[own] / (sizes[own] - 1) as f64;
        let b = (0..k)
            .filter(|&c| c != own && sizes[c] > 0)
            .map(|c| sums[c] / sizes[c] as f64)
            .fold(f64::INFINITY, f64::min);
        let spread = a.max(b);
        if spread > 0.0 {
            total += (b - a) / spread;
        }
    }
    Some(total / n as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::numeric::squared_distance;

    fn euclidean(points: &[Vec<f64>]) -> Condensed {
        Condensed::pairwise(points, |a, b| squared_distance(a, b).sqrt())
    }

    #[test]
    fn matches_a_hand_worked_example() {
        // 1-D points 0, 1 | 5. For 0: a = 1, b = 5 -> 0.8. For 1: a = 1,
        // b = 4 -> 0.75. The singleton scores 0. Mean = 1.55 / 3.
        let points = vec![vec![0.0], vec![1.0], vec![5.0]];
        let score = silhouette_score(&euclidean(&points), &[0, 0, 1]).unwrap();
        assert!((score - 1.55 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn is_undefined_for_a_single_cluster() {
        let points = vec![vec![0.0], vec![1.0]];
        assert_eq!(silhouette_score(&euclidean(&points), &[0, 0]), None);
    }
}
