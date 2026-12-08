//! Fighter archetypes: standardise, reduce with PCA, sweep k with the
//! silhouette score, cluster with k-means, and cross-check with Ward.

use std::fmt;
use std::ops::RangeInclusive;
use std::str::FromStr;

use super::error::{AnalysisError, Result};
use super::kmeans::KMeans;
use super::numeric::{Condensed, squared_distance, standardize};
use super::pca::Pca;
use super::profiles::{ClusterProfile, cluster_profiles};
use super::silhouette::silhouette_score;
use super::style::StyleMatrix;
use super::ward::Dendrogram;

/// How many archetypes to form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClusterCount {
    /// The k with the best silhouette in the sweep. Fighter styles form a
    /// continuum, so the curve is nearly flat and this often lands on a
    /// trivial k = 2.
    Auto,
    /// A fixed k, chosen for readable archetypes.
    Fixed(usize),
}

impl Default for ClusterCount {
    /// Six archetypes: the granularity that reads well for UFC styles.
    fn default() -> Self {
        Self::Fixed(6)
    }
}

impl FromStr for ClusterCount {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        match s.parse::<usize>() {
            Ok(k) if k >= 2 => Ok(Self::Fixed(k)),
            _ => Err(format!(
                "expected `auto` or a whole number of at least 2, got `{s}`"
            )),
        }
    }
}

impl fmt::Display for ClusterCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => f.write_str("auto"),
            Self::Fixed(k) => write!(f, "{k}"),
        }
    }
}

/// Clustering settings.
#[derive(Debug, Clone, PartialEq)]
pub struct ArchetypeConfig {
    /// How many clusters to form.
    pub clusters: ClusterCount,
    /// The k values the silhouette/inertia sweep evaluates.
    pub sweep: RangeInclusive<usize>,
    /// Share of variance the clustering PCA must retain.
    pub variance: f64,
}

impl Default for ArchetypeConfig {
    fn default() -> Self {
        Self {
            clusters: ClusterCount::default(),
            sweep: 2..=8,
            variance: 0.95,
        }
    }
}

/// One point of the k sweep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SweepPoint {
    /// Number of clusters.
    pub k: usize,
    /// Mean silhouette (`None` when only one cluster was populated).
    pub silhouette: Option<f64>,
    /// K-means inertia, for the elbow curve.
    pub inertia: f64,
}

/// The finished archetype clustering.
#[derive(Debug, Clone, PartialEq)]
pub struct Archetypes {
    /// Number of clusters formed.
    pub k: usize,
    /// The k the silhouette sweep preferred (equal to `k` under `Auto`).
    pub silhouette_k: usize,
    /// The sweep, for the silhouette/elbow chart.
    pub sweep: Vec<SweepPoint>,
    /// PCA components the clustering used.
    pub components: usize,
    /// Variance those components retain.
    pub explained_variance: f64,
    /// K-means cluster of each fighter (cluster `0` is the largest).
    pub labels: Vec<usize>,
    /// Ward cluster of each fighter at the same k, for comparison.
    pub ward_labels: Vec<usize>,
    /// Per-cluster profiles, cluster `0` first.
    pub profiles: Vec<ClusterProfile>,
    /// Each fighter's position on the first two principal components.
    pub projection: Vec<[f64; 2]>,
    /// Variance share of those two components.
    pub projection_variance: [f64; 2],
    /// The Ward merge tree over the standardised features.
    pub dendrogram: Dendrogram,
}

/// Clusters the fighters in `matrix` into archetypes.
pub fn find_archetypes(matrix: &StyleMatrix, config: &ArchetypeConfig) -> Result<Archetypes> {
    let n = matrix.len();
    if let ClusterCount::Fixed(k) = config.clusters
        && !(2..=n).contains(&k)
    {
        return Err(AnalysisError::InvalidClusterCount { k, fighters: n });
    }
    let (low, high) = (*config.sweep.start(), *config.sweep.end());
    if high < low.max(2) {
        return Err(AnalysisError::EmptySweep { low, high });
    }
    let scaled = standardize(&matrix.to_points());
    let pca = Pca::fit(&scaled);
    let components = pca.components_for(config.variance.min(0.999));
    let reduced = pca.project(&scaled, components);

    let sweep = sweep(&reduced, config.sweep.clone());
    let silhouette_k = best_silhouette(&sweep).unwrap_or(2.min(n));
    let k = match config.clusters {
        ClusterCount::Auto => silhouette_k,
        ClusterCount::Fixed(k) => k,
    };
    let labels = KMeans::new(k).fit(&reduced).labels;
    let dendrogram = Dendrogram::ward(&scaled);
    let ward_labels = dendrogram.cut(k);

    let ratio = pca.explained_ratio();
    Ok(Archetypes {
        k,
        silhouette_k,
        sweep,
        components,
        explained_variance: pca.explained_by(components),
        profiles: cluster_profiles(matrix, &labels),
        labels,
        ward_labels,
        projection: pca
            .project(&scaled, 2)
            .into_iter()
            .map(|p| [p[0], p.get(1).copied().unwrap_or(0.0)])
            .collect(),
        projection_variance: [ratio[0], ratio.get(1).copied().unwrap_or(0.0)],
        dendrogram,
    })
}

/// K-means inertia and silhouette for each k in range (capped below the
/// point count, where silhouette stops being meaningful).
fn sweep(points: &[Vec<f64>], range: RangeInclusive<usize>) -> Vec<SweepPoint> {
    let distances = Condensed::pairwise(points, |a, b| squared_distance(a, b).sqrt());
    let highest = (*range.end()).min(points.len().saturating_sub(1));
    (*range.start().max(&2)..=highest)
        .map(|k| {
            let fit = KMeans::new(k).fit(points);
            SweepPoint {
                k,
                silhouette: silhouette_score(&distances, &fit.labels),
                inertia: fit.inertia,
            }
        })
        .collect()
}

/// The k with the highest silhouette (the smaller k on a tie).
fn best_silhouette(sweep: &[SweepPoint]) -> Option<usize> {
    sweep
        .iter()
        .filter_map(|p| p.silhouette.map(|s| (p.k, s)))
        .fold(None, |best: Option<(usize, f64)>, (k, s)| match best {
            Some((_, top)) if top >= s => best,
            _ => Some((k, s)),
        })
        .map(|(k, _)| k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::style::{N_STYLE, StyleRow};

    #[test]
    fn cluster_count_parses_auto_and_numbers() {
        assert_eq!("auto".parse::<ClusterCount>(), Ok(ClusterCount::Auto));
        assert_eq!("6".parse::<ClusterCount>(), Ok(ClusterCount::Fixed(6)));
        assert!("1".parse::<ClusterCount>().is_err());
        assert!("six".parse::<ClusterCount>().is_err());
    }

    /// Three style groups, separated on different features.
    fn groups() -> StyleMatrix {
        let mut rows: Vec<StyleRow> = Vec::new();
        for (group, size) in [(0usize, 12), (1, 8), (2, 5)] {
            for i in 0..size {
                let mut row = [0.0; N_STYLE];
                row[group * 4] = 10.0;
                row[19] = f64::from(i) * 0.01;
                rows.push(row);
            }
        }
        StyleMatrix::from_rows((0..rows.len()).map(|i| i.to_string()).collect(), rows)
    }

    #[test]
    fn auto_finds_planted_groups_and_ward_agrees() {
        let config = ArchetypeConfig {
            clusters: ClusterCount::Auto,
            ..ArchetypeConfig::default()
        };
        let result = find_archetypes(&groups(), &config).unwrap();
        assert_eq!(result.k, 3);
        let expected: Vec<usize> = [vec![0; 12], vec![1; 8], vec![2; 5]].concat();
        assert_eq!(result.labels, expected);
        assert_eq!(result.ward_labels, expected);
        assert_eq!(
            result.profiles.iter().map(|p| p.size).collect::<Vec<_>>(),
            [12, 8, 5]
        );
        assert_eq!(result.sweep.first().map(|p| p.k), Some(2));
        assert_eq!(result.sweep.last().map(|p| p.k), Some(8));
    }

    #[test]
    fn fixed_k_must_fit_the_data() {
        let config = ArchetypeConfig {
            clusters: ClusterCount::Fixed(40),
            ..ArchetypeConfig::default()
        };
        assert!(matches!(
            find_archetypes(&groups(), &config),
            Err(AnalysisError::InvalidClusterCount {
                k: 40,
                fighters: 25
            })
        ));
    }
}
