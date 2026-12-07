//! Unsupervised fighter-style analysis: archetype clustering and stat
//! relationship mining over one shared per-fighter feature matrix.
//!
//! 1. [`style`] builds the [`StyleMatrix`] (career averages, physical
//!    attributes, record rates and per-round aggregates; filtered, then
//!    median-imputed).
//! 2. [`archetypes`] standardises it, reduces it with [`pca`], clusters with
//!    [`kmeans`] (k picked by [`silhouette`] or fixed) and cross-checks with
//!    Ward [`ward`] linkage; [`profiles`] names each cluster.
//! 3. [`correlation`] and [`rules`] mine pairwise and itemset relationships.
//! 4. [`output`] writes the CSV tables and [`plots`] the SVG charts.

pub mod archetypes;
pub mod correlation;
mod error;
pub mod kmeans;
pub mod numeric;
pub mod output;
pub mod pca;
pub mod plots;
pub mod profiles;
pub mod rules;
pub mod silhouette;
pub mod style;
pub mod ward;

use mma_data::Database;

pub use archetypes::{ArchetypeConfig, Archetypes, ClusterCount};
pub use correlation::{CorrelatedPair, CorrelationMatrix, CorrelationMethod};
pub use error::{AnalysisError, Result};
pub use rules::{Rule, RuleThresholds};
pub use style::{StyleFilter, StyleMatrix};

/// Everything the analysis can be tuned by.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AnalysisConfig {
    /// Which fighters to include.
    pub filter: StyleFilter,
    /// How to cluster them.
    pub archetypes: ArchetypeConfig,
    /// Rule-mining thresholds.
    pub rules: RuleThresholds,
}

/// How many of the strongest pairs to report per correlation method.
pub const TOP_CORRELATIONS: usize = 25;

/// The complete analysis.
#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    /// The feature matrix everything was computed from.
    pub matrix: StyleMatrix,
    /// The archetype clustering.
    pub archetypes: Archetypes,
    /// Pearson correlations between every pair of features.
    pub pearson: CorrelationMatrix,
    /// The strongest Pearson pairs followed by the strongest Spearman pairs.
    pub top_correlations: Vec<CorrelatedPair>,
    /// Association rules, strongest lift first.
    pub rules: Vec<Rule>,
}

impl Analysis {
    /// Loads every table the analysis needs and runs it.
    pub fn from_database(db: &Database, config: &AnalysisConfig) -> Result<Self> {
        let matrix = StyleMatrix::build(
            &db.fighters()?,
            &db.fights()?,
            &db.round_stats()?,
            &config.filter,
        )?;
        Self::run(matrix, config)
    }

    /// Runs the analysis on an already built matrix.
    pub fn run(matrix: StyleMatrix, config: &AnalysisConfig) -> Result<Self> {
        let archetypes = archetypes::find_archetypes(&matrix, &config.archetypes)?;
        let pearson = CorrelationMatrix::compute(&matrix, CorrelationMethod::Pearson);
        let spearman = CorrelationMatrix::compute(&matrix, CorrelationMethod::Spearman);
        let top_correlations = [&pearson, &spearman]
            .iter()
            .flat_map(|m| m.strongest_pairs(TOP_CORRELATIONS))
            .collect();
        let rules = rules::mine_rules(&matrix, &config.rules);
        Ok(Self {
            matrix,
            archetypes,
            pearson,
            top_correlations,
            rules,
        })
    }
}
