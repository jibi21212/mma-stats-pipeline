//! Small dense-data helpers shared by the clustering routines.

/// Squared Euclidean distance between two equal-length points.
pub fn squared_distance(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
}

/// Standardises every column to zero mean and unit (population) variance.
/// A constant column is only centred, never divided by zero.
pub fn standardize(points: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let Some(first) = points.first() else {
        return Vec::new();
    };
    let n = points.len() as f64;
    let dims = first.len();
    let means: Vec<f64> = (0..dims)
        .map(|d| points.iter().map(|p| p[d]).sum::<f64>() / n)
        .collect();
    let scales: Vec<f64> = (0..dims)
        .map(|d| {
            let variance = points
                .iter()
                .map(|p| (p[d] - means[d]).powi(2))
                .sum::<f64>()
                / n;
            if variance > 0.0 { variance.sqrt() } else { 1.0 }
        })
        .collect();
    points
        .iter()
        .map(|p| (0..dims).map(|d| (p[d] - means[d]) / scales[d]).collect())
        .collect()
}

/// A symmetric matrix with a zero diagonal, stored as its strict upper
/// triangle (the "condensed" form), so `n` points cost `n(n-1)/2` cells.
#[derive(Debug, Clone, PartialEq)]
pub struct Condensed {
    n: usize,
    cells: Vec<f64>,
}

impl Condensed {
    /// Pairwise values `f(points[i], points[j])` for every `i < j`.
    pub fn pairwise(points: &[Vec<f64>], f: impl Fn(&[f64], &[f64]) -> f64) -> Self {
        let n = points.len();
        let mut cells = Vec::with_capacity(n * n.saturating_sub(1) / 2);
        for i in 0..n {
            for j in i + 1..n {
                cells.push(f(&points[i], &points[j]));
            }
        }
        Self { n, cells }
    }

    /// Number of points.
    pub fn len(&self) -> usize {
        self.n
    }

    /// Whether there are no points.
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// The value between points `i` and `j` (`0` on the diagonal).
    pub fn get(&self, i: usize, j: usize) -> f64 {
        if i == j {
            0.0
        } else {
            self.cells[self.index(i, j)]
        }
    }

    /// Overwrites the value between distinct points `i` and `j`.
    pub fn set(&mut self, i: usize, j: usize, value: f64) {
        let index = self.index(i, j);
        self.cells[index] = value;
    }

    fn index(&self, i: usize, j: usize) -> usize {
        debug_assert!(i != j && i < self.n && j < self.n);
        let (i, j) = if i < j { (i, j) } else { (j, i) };
        // Rows 0..i hold (n-1) + (n-2) + ... + (n-i) cells.
        i * self.n - i * (i + 1) / 2 + (j - i - 1)
    }
}

/// Renumbers cluster labels so cluster `0` is the largest, ties broken by the
/// first row that appears in each cluster. Clusters with no members vanish.
pub fn relabel_by_size(labels: &[usize]) -> Vec<usize> {
    let mut stats: Vec<(usize, usize, usize)> = Vec::new(); // (label, size, first row)
    for (row, &label) in labels.iter().enumerate() {
        match stats.iter_mut().find(|s| s.0 == label) {
            Some(s) => s.1 += 1,
            None => stats.push((label, 1, row)),
        }
    }
    stats.sort_by_key(|&(_, size, first)| (std::cmp::Reverse(size), first));
    labels
        .iter()
        .map(|label| {
            stats
                .iter()
                .position(|s| s.0 == *label)
                .expect("label seen")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standardize_gives_unit_population_variance() {
        let points = vec![vec![1.0, 5.0], vec![3.0, 5.0]];
        // Column 0: mean 2, population std 1. Column 1: constant.
        assert_eq!(standardize(&points), [[-1.0, 0.0], [1.0, 0.0]]);
    }

    #[test]
    fn condensed_indexing_covers_every_pair_once() {
        let points: Vec<Vec<f64>> = (0..5).map(|i| vec![f64::from(i)]).collect();
        let m = Condensed::pairwise(&points, |a, b| (a[0] - b[0]).abs());
        for i in 0..5 {
            for j in 0..5 {
                assert_eq!(m.get(i, j), (i as f64 - j as f64).abs());
            }
        }
    }

    #[test]
    fn relabelling_puts_the_largest_cluster_first() {
        assert_eq!(relabel_by_size(&[7, 3, 3, 7, 3, 9]), [1, 0, 0, 1, 0, 2]);
        // Equal sizes: the cluster seen first wins.
        assert_eq!(relabel_by_size(&[4, 2, 2, 4]), [0, 1, 1, 0]);
    }
}
