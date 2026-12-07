//! K-means clustering: greedy k-means++ seeding, Lloyd iterations, and the
//! best of several seeded restarts.

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

use super::numeric::{relabel_by_size, squared_distance};

/// K-means settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KMeans {
    /// Number of clusters.
    pub k: usize,
    /// Independent restarts; the one with the lowest inertia wins.
    pub restarts: usize,
    /// Lloyd iterations per restart.
    pub max_iterations: usize,
    /// Stop once centroids move less than this fraction of the data's mean
    /// per-dimension variance (squared, summed over centroids).
    pub tolerance: f64,
    /// Seed for the k-means++ draws, so runs are reproducible.
    pub seed: u64,
}

impl KMeans {
    /// The usual settings for `k` clusters: 10 restarts of up to 300
    /// iterations, tolerance `1e-4`, seed 42.
    pub fn new(k: usize) -> Self {
        Self {
            k,
            restarts: 10,
            max_iterations: 300,
            tolerance: 1e-4,
            seed: 42,
        }
    }

    /// Clusters `points` (at least `k` of them). Labels are renumbered so
    /// cluster `0` is the largest.
    pub fn fit(&self, points: &[Vec<f64>]) -> KMeansFit {
        assert!(
            self.k >= 1 && points.len() >= self.k,
            "need at least k points"
        );
        let mut rng = ChaCha8Rng::seed_from_u64(self.seed);
        let tolerance = self.tolerance * mean_variance(points);
        let best = (0..self.restarts.max(1))
            .map(|_| {
                let seeds = plus_plus_seeds(points, self.k, &mut rng);
                lloyd(points, seeds, self.max_iterations, tolerance)
            })
            .min_by(|a, b| a.inertia.total_cmp(&b.inertia))
            .expect("at least one restart");
        KMeansFit {
            labels: relabel_by_size(&best.labels),
            inertia: best.inertia,
        }
    }
}

/// A finished clustering.
#[derive(Debug, Clone, PartialEq)]
pub struct KMeansFit {
    /// Cluster of each point, largest cluster first.
    pub labels: Vec<usize>,
    /// Sum of squared distances from each point to its centroid.
    pub inertia: f64,
}

struct Run {
    labels: Vec<usize>,
    inertia: f64,
}

/// Greedy k-means++: each new centre is the best (lowest total potential) of
/// `2 + ln k` candidates drawn in proportion to squared distance from the
/// nearest centre chosen so far.
fn plus_plus_seeds(points: &[Vec<f64>], k: usize, rng: &mut ChaCha8Rng) -> Vec<Vec<f64>> {
    let trials = 2 + (k as f64).ln().floor() as usize;
    let mut centres = vec![points[rng.random_range(0..points.len())].clone()];
    let mut nearest: Vec<f64> = points
        .iter()
        .map(|p| squared_distance(p, &centres[0]))
        .collect();
    while centres.len() < k {
        let candidates = (0..trials).map(|_| weighted_pick(&nearest, rng));
        let (choice, updated) = candidates
            .map(|c| {
                let updated: Vec<f64> = points
                    .iter()
                    .zip(&nearest)
                    .map(|(p, &d)| d.min(squared_distance(p, &points[c])))
                    .collect();
                (c, updated)
            })
            .min_by(|a, b| a.1.iter().sum::<f64>().total_cmp(&b.1.iter().sum::<f64>()))
            .expect("at least one trial");
        centres.push(points[choice].clone());
        nearest = updated;
    }
    centres
}

/// An index drawn with probability proportional to `weights` (uniform when
/// every weight is zero, i.e. all points coincide with a centre).
fn weighted_pick(weights: &[f64], rng: &mut ChaCha8Rng) -> usize {
    let total: f64 = weights.iter().sum();
    if total <= 0.0 {
        return rng.random_range(0..weights.len());
    }
    let mut target = rng.random::<f64>() * total;
    for (i, w) in weights.iter().enumerate() {
        if target < *w {
            return i;
        }
        target -= w;
    }
    weights.len() - 1
}

fn lloyd(points: &[Vec<f64>], mut centres: Vec<Vec<f64>>, max_iter: usize, tolerance: f64) -> Run {
    let mut labels = assign(points, &centres);
    for _ in 0..max_iter {
        let moved = update_centres(points, &labels, &mut centres);
        labels = assign(points, &centres);
        if moved <= tolerance {
            break;
        }
    }
    let inertia = points
        .iter()
        .zip(&labels)
        .map(|(p, &l)| squared_distance(p, &centres[l]))
        .sum();
    Run { labels, inertia }
}

fn assign(points: &[Vec<f64>], centres: &[Vec<f64>]) -> Vec<usize> {
    points.iter().map(|p| nearest_centre(p, centres)).collect()
}

fn nearest_centre(point: &[f64], centres: &[Vec<f64>]) -> usize {
    centres
        .iter()
        .enumerate()
        .min_by(|a, b| squared_distance(point, a.1).total_cmp(&squared_distance(point, b.1)))
        .map(|(i, _)| i)
        .expect("at least one centre")
}

/// Moves every centre to its members' mean and returns the total squared
/// shift. An emptied cluster is re-seeded at the point farthest from its
/// current centre, so `k` clusters always survive.
fn update_centres(points: &[Vec<f64>], labels: &[usize], centres: &mut [Vec<f64>]) -> f64 {
    let dims = points[0].len();
    let mut sums = vec![vec![0.0; dims]; centres.len()];
    let mut counts = vec![0usize; centres.len()];
    for (p, &l) in points.iter().zip(labels) {
        counts[l] += 1;
        sums[l].iter_mut().zip(p).for_each(|(s, x)| *s += x);
    }
    let mut moved = 0.0;
    for c in 0..centres.len() {
        let next = if counts[c] == 0 {
            farthest_point(points, labels, centres).clone()
        } else {
            sums[c].iter().map(|s| s / counts[c] as f64).collect()
        };
        moved += squared_distance(&centres[c], &next);
        centres[c] = next;
    }
    moved
}

fn farthest_point<'a>(
    points: &'a [Vec<f64>],
    labels: &[usize],
    centres: &[Vec<f64>],
) -> &'a Vec<f64> {
    points
        .iter()
        .zip(labels)
        .max_by(|a, b| {
            squared_distance(a.0, &centres[*a.1]).total_cmp(&squared_distance(b.0, &centres[*b.1]))
        })
        .map(|(p, _)| p)
        .expect("at least one point")
}

fn mean_variance(points: &[Vec<f64>]) -> f64 {
    let n = points.len() as f64;
    let dims = points[0].len();
    let total: f64 = (0..dims)
        .map(|d| {
            let mean = points.iter().map(|p| p[d]).sum::<f64>() / n;
            points.iter().map(|p| (p[d] - mean).powi(2)).sum::<f64>() / n
        })
        .sum();
    total / dims.max(1) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blobs() -> Vec<Vec<f64>> {
        // Three tight, well separated groups of sizes 5, 4 and 3.
        let mut points = Vec::new();
        for (centre, size) in [((0.0, 0.0), 5), ((10.0, 0.0), 4), ((0.0, 10.0), 3)] {
            for i in 0..size {
                let jitter = f64::from(i) * 0.1;
                points.push(vec![centre.0 + jitter, centre.1 - jitter]);
            }
        }
        points
    }

    #[test]
    fn recovers_separated_groups_largest_first() {
        let fit = KMeans::new(3).fit(&blobs());
        assert_eq!(fit.labels, [0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2]);
        // Within-group spread only: jitters 0..0.4 on both axes around each mean.
        let within: f64 = [5, 4, 3]
            .iter()
            .map(|&size| {
                let offsets: Vec<f64> = (0..size).map(|i| f64::from(i) * 0.1).collect();
                let mean = offsets.iter().sum::<f64>() / f64::from(size);
                offsets
                    .iter()
                    .map(|o| 2.0 * (o - mean).powi(2))
                    .sum::<f64>()
            })
            .sum();
        assert!((fit.inertia - within).abs() < 1e-9);
    }

    #[test]
    fn is_reproducible_for_a_seed() {
        let points = blobs();
        assert_eq!(KMeans::new(2).fit(&points), KMeans::new(2).fit(&points));
    }

    #[test]
    fn one_cluster_per_point_has_zero_inertia() {
        let points = blobs();
        let fit = KMeans::new(points.len()).fit(&points);
        assert_eq!(fit.inertia, 0.0);
    }
}
