//! Per-cluster summaries with a readable archetype label.

use super::style::{N_STYLE, STYLE_FEATURES, StyleMatrix, StyleRow};
use crate::stats;

/// How many standout features name an archetype.
const LABEL_FEATURES: usize = 2;
/// Deviations this close to zero say nothing about a cluster.
const NEGLIGIBLE_Z: f64 = 1e-8;
/// The label of a cluster that stands out on nothing.
const BALANCED: &str = "balanced generalist";

/// One cluster's size, feature means and suggested archetype.
#[derive(Debug, Clone, PartialEq)]
pub struct ClusterProfile {
    /// Cluster number.
    pub cluster: usize,
    /// Number of fighters in it.
    pub size: usize,
    /// e.g. `"takedown-heavy grappler / control-time dominant"`.
    pub label: String,
    /// Mean of every style feature over the cluster's fighters.
    pub means: StyleRow,
}

/// Profiles for clusters `0..k` given each fighter's cluster.
///
/// A cluster's label comes from the features where its mean deviates most
/// from the other clusters' means (z-scored across clusters), phrased by
/// direction, for example "high-volume striker" or "hard to hit".
pub fn cluster_profiles(matrix: &StyleMatrix, labels: &[usize]) -> Vec<ClusterProfile> {
    let k = labels.iter().max().map_or(0, |m| m + 1);
    let mut sums = vec![[0.0; N_STYLE]; k];
    let mut sizes = vec![0usize; k];
    for (row, &label) in matrix.rows().iter().zip(labels) {
        sizes[label] += 1;
        sums[label].iter_mut().zip(row).for_each(|(s, v)| *s += v);
    }
    let means: Vec<StyleRow> = sums
        .iter()
        .zip(&sizes)
        .map(|(sum, &size)| sum.map(|s| s / size.max(1) as f64))
        .collect();
    let z = deviations(&means);
    (0..k)
        .map(|cluster| ClusterProfile {
            cluster,
            size: sizes[cluster],
            label: archetype_label(&z[cluster]),
            means: means[cluster],
        })
        .collect()
}

/// Each cluster mean as a z-score against the spread of cluster means
/// (population deviation; a feature equal across clusters scores `0`).
fn deviations(means: &[StyleRow]) -> Vec<StyleRow> {
    let column_stats: Vec<(f64, f64)> = (0..N_STYLE)
        .map(|f| {
            let column: Vec<f64> = means.iter().map(|m| m[f]).collect();
            (
                stats::mean(&column).unwrap_or(0.0),
                stats::population_std(&column).unwrap_or(0.0),
            )
        })
        .collect();
    means
        .iter()
        .map(|m| {
            std::array::from_fn(|f| {
                let (mean, std) = column_stats[f];
                if std > 0.0 { (m[f] - mean) / std } else { 0.0 }
            })
        })
        .collect()
}

/// The phrases for a cluster's largest absolute deviations, strongest first.
fn archetype_label(z: &StyleRow) -> String {
    let mut ranked: Vec<usize> = (0..N_STYLE).collect();
    ranked.sort_by(|&a, &b| z[b].abs().total_cmp(&z[a].abs()));
    let parts: Vec<&str> = ranked
        .into_iter()
        .take(LABEL_FEATURES)
        .filter(|&f| z[f].abs() > NEGLIGIBLE_Z)
        .map(|f| {
            let feature = &STYLE_FEATURES[f];
            if z[f] > 0.0 {
                feature.high
            } else {
                feature.low
            }
        })
        .collect();
    if parts.is_empty() {
        BALANCED.to_owned()
    } else {
        parts.join(" / ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index_of(name: &str) -> usize {
        STYLE_FEATURES.iter().position(|f| f.name == name).unwrap()
    }

    #[test]
    fn labels_name_the_strongest_deviations_by_direction() {
        let (slpm, td_avg, sapm) = (index_of("slpm"), index_of("td_avg"), index_of("sapm"));
        let mut striker = [0.0; N_STYLE];
        striker[slpm] = 9.0;
        striker[sapm] = 1.0;
        let mut wrestler = [0.0; N_STYLE];
        wrestler[td_avg] = 6.0;
        wrestler[sapm] = 3.0;
        let matrix = StyleMatrix::from_rows(
            vec!["a".into(), "b".into(), "c".into()],
            vec![striker, wrestler, wrestler],
        );
        let profiles = cluster_profiles(&matrix, &[0, 1, 1]);
        assert_eq!(profiles[1].size, 2);
        assert_eq!(profiles[1].means[td_avg], 6.0);
        // With two clusters every differing feature has |z| = 1, so ties keep
        // column order: slpm, then sapm, then td_avg.
        assert_eq!(profiles[0].label, "high-volume striker / hard to hit");
        assert_eq!(profiles[1].label, "low-output striker / gets hit a lot");
    }

    #[test]
    fn identical_clusters_are_balanced() {
        let matrix = StyleMatrix::from_rows(vec!["a".into(), "b".into()], vec![[1.0; N_STYLE]; 2]);
        let profiles = cluster_profiles(&matrix, &[0, 1]);
        assert!(profiles.iter().all(|p| p.label == BALANCED));
    }
}
