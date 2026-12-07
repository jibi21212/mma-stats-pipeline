//! Agglomerative clustering with Ward linkage.
//!
//! Uses the nearest-neighbour-chain algorithm, which needs `O(n^2)` time and
//! the condensed distance matrix as memory, so a couple of thousand fighters
//! cluster in well under a second. Ward's criterion is reducible, which is
//! what makes the chain algorithm exact.

use super::numeric::{Condensed, relabel_by_size, squared_distance};

/// One merge of two clusters.
///
/// Cluster ids follow the usual linkage convention: `0..n` are the original
/// points and the cluster formed by merge `m` (in height order) is `n + m`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Merge {
    /// The lower cluster id.
    pub left: usize,
    /// The higher cluster id.
    pub right: usize,
    /// Ward distance between the two clusters.
    pub height: f64,
    /// Points in the merged cluster.
    pub size: usize,
}

/// The full merge tree, lowest merge first.
#[derive(Debug, Clone, PartialEq)]
pub struct Dendrogram {
    leaves: usize,
    merges: Vec<Merge>,
}

impl Dendrogram {
    /// Builds the Ward tree over `points`.
    pub fn ward(points: &[Vec<f64>]) -> Self {
        let n = points.len();
        let distances = Condensed::pairwise(points, squared_distance);
        let raw = nn_chain(distances);
        Self {
            leaves: n,
            merges: label_merges(n, raw),
        }
    }

    /// Number of original points.
    pub fn leaves(&self) -> usize {
        self.leaves
    }

    /// Every merge, lowest first.
    pub fn merges(&self) -> &[Merge] {
        &self.merges
    }

    /// Flat clusters from stopping once `k` clusters remain, renumbered so
    /// cluster `0` is the largest.
    pub fn cut(&self, k: usize) -> Vec<usize> {
        let mut sets = DisjointSets::new(self.leaves);
        let merges_to_apply = self.leaves.saturating_sub(k.max(1));
        for merge in &self.merges[..merges_to_apply] {
            sets.union(
                self.representative(merge.left),
                self.representative(merge.right),
            );
        }
        let roots: Vec<usize> = (0..self.leaves).map(|i| sets.find(i)).collect();
        relabel_by_size(&roots)
    }

    /// Any original point inside cluster `id`.
    fn representative(&self, mut id: usize) -> usize {
        while id >= self.leaves {
            id = self.merges[id - self.leaves].left;
        }
        id
    }
}

/// A merge as the chain discovers it: point slots, not yet in height order.
struct RawMerge {
    a: usize,
    b: usize,
    height: f64,
}

/// The nearest-neighbour chain over squared Euclidean distances, updated
/// with the Lance-Williams formula for Ward. Reported heights are the square
/// roots, matching the usual Ward linkage distance.
fn nn_chain(mut d: Condensed) -> Vec<RawMerge> {
    let n = d.len();
    let mut size = vec![1usize; n];
    let mut active = vec![true; n];
    let mut chain: Vec<usize> = Vec::with_capacity(n);
    let mut merges = Vec::with_capacity(n.saturating_sub(1));

    while merges.len() + 1 < n {
        if chain.is_empty() {
            chain.push(active.iter().position(|&a| a).expect("an active cluster"));
        }
        let (x, y, best) = loop {
            let x = *chain.last().expect("non-empty chain");
            let previous = chain.len().checked_sub(2).map(|i| chain[i]);
            let mut y = previous;
            let mut best = previous.map_or(f64::INFINITY, |p| d.get(x, p));
            for (i, _) in active.iter().enumerate().filter(|(i, a)| **a && *i != x) {
                let dist = d.get(x, i);
                if dist < best {
                    best = dist;
                    y = Some(i);
                }
            }
            let y = y.expect("another active cluster");
            if Some(y) == previous {
                break (x, y, best);
            }
            chain.push(y);
        };
        chain.truncate(chain.len() - 2);

        // The merged cluster lives on in slot `y`; `x` retires.
        let (nx, ny) = (size[x] as f64, size[y] as f64);
        for (i, _) in active
            .iter()
            .enumerate()
            .filter(|(i, a)| **a && *i != x && *i != y)
        {
            let ni = size[i] as f64;
            let updated =
                ((nx + ni) * d.get(i, x) + (ny + ni) * d.get(i, y) - ni * best) / (nx + ny + ni);
            d.set(i, y, updated);
        }
        active[x] = false;
        size[y] += size[x];
        merges.push(RawMerge {
            a: x,
            b: y,
            height: best.max(0.0).sqrt(),
        });
    }
    merges
}

/// Sorts merges by height and rewrites point slots as cluster ids.
fn label_merges(n: usize, mut raw: Vec<RawMerge>) -> Vec<Merge> {
    raw.sort_by(|p, q| p.height.total_cmp(&q.height));
    let mut sets = DisjointSets::new(n);
    // The current cluster id of each set, indexed by its root point.
    let mut cluster_of: Vec<usize> = (0..n).collect();
    let mut cluster_size = vec![1usize; n];
    raw.iter()
        .enumerate()
        .map(|(m, merge)| {
            let (ra, rb) = (sets.find(merge.a), sets.find(merge.b));
            let (ca, cb) = (cluster_of[ra], cluster_of[rb]);
            let size = cluster_size[ra] + cluster_size[rb];
            let root = sets.union(ra, rb);
            cluster_of[root] = n + m;
            cluster_size[root] = size;
            Merge {
                left: ca.min(cb),
                right: ca.max(cb),
                height: merge.height,
                size,
            }
        })
        .collect()
}

/// Union-find with path halving.
struct DisjointSets {
    parent: Vec<usize>,
}

impl DisjointSets {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }

    /// Joins the sets of `a` and `b` and returns the surviving root.
    fn union(&mut self, a: usize, b: usize) -> usize {
        let (ra, rb) = (self.find(a), self.find(b));
        self.parent[rb] = ra;
        ra
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_match_hand_computed_ward_distances() {
        // 1-D points 0, 1, 5. Ward distance between clusters A, B is
        // sqrt(2 |A||B| / (|A|+|B|)) * |mean(A) - mean(B)|.
        // First {0}+{1}: sqrt(2*1*1/2) * 1 = 1.
        // Then {0,1}+{5}: sqrt(2*2*1/3) * 4.5 = 4.5 * sqrt(4/3).
        let points = vec![vec![0.0], vec![1.0], vec![5.0]];
        let tree = Dendrogram::ward(&points);
        let merges = tree.merges();
        assert_eq!((merges[0].left, merges[0].right, merges[0].size), (0, 1, 2));
        assert!((merges[0].height - 1.0).abs() < 1e-12);
        assert_eq!((merges[1].left, merges[1].right, merges[1].size), (2, 3, 3));
        assert!((merges[1].height - 4.5 * (4.0f64 / 3.0).sqrt()).abs() < 1e-12);
    }

    #[test]
    fn cutting_recovers_separated_groups() {
        let mut points = Vec::new();
        for (centre, size) in [(0.0, 4), (50.0, 2), (100.0, 3)] {
            for i in 0..size {
                points.push(vec![centre + f64::from(i)]);
            }
        }
        let tree = Dendrogram::ward(&points);
        assert_eq!(tree.cut(3), [0, 0, 0, 0, 2, 2, 1, 1, 1]);
        assert_eq!(tree.cut(1), [0; 9]);
        assert_eq!(tree.cut(9), relabel_by_size(&[0, 1, 2, 3, 4, 5, 6, 7, 8]));
    }

    #[test]
    fn heights_never_decrease() {
        let points: Vec<Vec<f64>> = (0..40)
            .map(|i| {
                let t = f64::from(i);
                vec![(t * 1.7).sin() * 10.0, (t * 0.3).cos() * 4.0 + t * 0.1]
            })
            .collect();
        let tree = Dendrogram::ward(&points);
        assert_eq!(tree.merges().len(), 39);
        assert!(tree.merges().windows(2).all(|w| w[0].height <= w[1].height));
        assert_eq!(tree.merges().last().unwrap().size, 40);
    }
}
