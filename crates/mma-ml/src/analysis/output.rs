//! Writes the analysis tables as CSV files.

use std::fs;
use std::path::{Path, PathBuf};

use super::error::{AnalysisError, Result};
use super::rules::render_items;
use super::style::{STYLE_FEATURES, StyleRow};
use super::{Analysis, plots};

/// Fighter clusters with their cluster numbers and a few headline stats.
pub const FIGHTER_CLUSTERS: &str = "fighter_clusters.csv";
/// Per-cluster size, archetype label and feature means.
pub const CLUSTER_PROFILES: &str = "cluster_profiles.csv";
/// The strongest Pearson and Spearman feature pairs.
pub const CORRELATIONS: &str = "correlations.csv";
/// Association rules ranked by lift.
pub const ASSOCIATION_RULES: &str = "association_rules.csv";

/// Stats repeated beside each fighter's cluster for quick reading.
const KEY_STATS: [&str; 7] = [
    "slpm",
    "str_acc",
    "td_avg",
    "sub_avg",
    "win_rate",
    "finish_rate",
    "avg_control_time",
];

/// Writes every CSV table and SVG chart into `dir` (created if missing) and
/// returns the written paths in a stable order.
pub fn write_all(analysis: &Analysis, dir: &Path) -> Result<Vec<PathBuf>> {
    fs::create_dir_all(dir).map_err(|source| AnalysisError::Io {
        path: dir.to_owned(),
        source,
    })?;
    let mut written = vec![
        write_csv(&dir.join(FIGHTER_CLUSTERS), |w| {
            fighter_clusters(analysis, w)
        })?,
        write_csv(&dir.join(CLUSTER_PROFILES), |w| {
            cluster_profiles(analysis, w)
        })?,
        write_csv(&dir.join(CORRELATIONS), |w| correlations(analysis, w))?,
        write_csv(&dir.join(ASSOCIATION_RULES), |w| {
            association_rules(analysis, w)
        })?,
    ];
    written.extend(plots::render_all(analysis, dir)?);
    Ok(written)
}

type CsvWriter = csv::Writer<fs::File>;

fn write_csv(path: &Path, fill: impl FnOnce(&mut CsvWriter) -> csv::Result<()>) -> Result<PathBuf> {
    let csv_error = |source| AnalysisError::Csv {
        path: path.to_owned(),
        source,
    };
    let mut writer = csv::Writer::from_path(path).map_err(csv_error)?;
    fill(&mut writer).map_err(csv_error)?;
    writer.flush().map_err(|source| AnalysisError::Io {
        path: path.to_owned(),
        source,
    })?;
    Ok(path.to_owned())
}

fn feature_index(name: &str) -> usize {
    STYLE_FEATURES
        .iter()
        .position(|f| f.name == name)
        .expect("known style feature")
}

fn fighter_clusters(analysis: &Analysis, w: &mut CsvWriter) -> csv::Result<()> {
    let mut header = vec!["name", "cluster", "ward_cluster"];
    header.extend(KEY_STATS);
    w.write_record(&header)?;
    let key: Vec<usize> = KEY_STATS.iter().map(|s| feature_index(s)).collect();
    let a = &analysis.archetypes;
    for (i, (name, row)) in analysis
        .matrix
        .names()
        .iter()
        .zip(analysis.matrix.rows())
        .enumerate()
    {
        let mut record = vec![
            name.clone(),
            a.labels[i].to_string(),
            a.ward_labels[i].to_string(),
        ];
        record.extend(key.iter().map(|&f| row[f].to_string()));
        w.write_record(&record)?;
    }
    Ok(())
}

fn cluster_profiles(analysis: &Analysis, w: &mut CsvWriter) -> csv::Result<()> {
    let mut header = vec!["cluster", "size", "archetype_label"];
    header.extend(STYLE_FEATURES.iter().map(|f| f.name));
    w.write_record(&header)?;
    for p in &analysis.archetypes.profiles {
        let mut record = vec![p.cluster.to_string(), p.size.to_string(), p.label.clone()];
        record.extend(numbers(&p.means));
        w.write_record(&record)?;
    }
    Ok(())
}

fn numbers(row: &StyleRow) -> impl Iterator<Item = String> + '_ {
    row.iter().map(f64::to_string)
}

fn correlations(analysis: &Analysis, w: &mut CsvWriter) -> csv::Result<()> {
    w.write_record([
        "feature_a",
        "feature_b",
        "correlation",
        "method",
        "abs_correlation",
    ])?;
    for pair in &analysis.top_correlations {
        w.write_record([
            pair.feature_a,
            pair.feature_b,
            &pair.correlation.to_string(),
            pair.method.name(),
            &pair.correlation.abs().to_string(),
        ])?;
    }
    Ok(())
}

fn association_rules(analysis: &Analysis, w: &mut CsvWriter) -> csv::Result<()> {
    w.write_record([
        "antecedents",
        "consequents",
        "support",
        "confidence",
        "lift",
        "leverage",
        "conviction",
    ])?;
    for rule in &analysis.rules {
        w.write_record([
            render_items(&rule.antecedent),
            render_items(&rule.consequent),
            rule.support.to_string(),
            rule.confidence.to_string(),
            rule.lift.to_string(),
            rule.leverage.to_string(),
            rule.conviction.to_string(),
        ])?;
    }
    Ok(())
}
