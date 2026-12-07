//! Errors from building the style matrix and writing the analysis outputs.

use std::path::PathBuf;

/// Everything that can stop the style analysis.
#[derive(Debug, thiserror::Error)]
pub enum AnalysisError {
    /// The database could not be opened or queried.
    #[error(transparent)]
    Data(#[from] mma_data::DataError),
    /// The `fighters` table is empty.
    #[error("the fighters table is empty; run the scraper to populate the database")]
    NoFighters,
    /// Too few fighters passed the quality filter to cluster.
    #[error(
        "only {kept} fighter(s) passed the quality filter (at least {min_fights} bouts, \
         career stats mostly present{round_data}); at least 2 are needed"
    )]
    TooFewFighters {
        /// How many fighters were kept.
        kept: usize,
        /// The minimum bout count in force.
        min_fights: i64,
        /// Extra text naming the round-data requirement, when it applied.
        round_data: &'static str,
    },
    /// The requested cluster count cannot be fitted to the data.
    #[error(
        "cannot form {k} clusters from {fighters} fighters; k must be between 2 and the fighter count"
    )]
    InvalidClusterCount {
        /// The requested number of clusters.
        k: usize,
        /// How many fighters there are.
        fighters: usize,
    },
    /// The requested k sweep contains no cluster count to evaluate.
    #[error("the k sweep {low}..={high} is empty; k-max must be at least k-min and at least 2")]
    EmptySweep {
        /// The smallest k requested.
        low: usize,
        /// The largest k requested.
        high: usize,
    },
    /// An output file could not be written.
    #[error("could not write {}", path.display())]
    Io {
        /// The file or directory being written.
        path: PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },
    /// A CSV file could not be written.
    #[error("could not write {}", path.display())]
    Csv {
        /// The CSV file.
        path: PathBuf,
        /// The underlying CSV error.
        source: csv::Error,
    },
    /// A chart could not be rendered.
    #[error("could not render {}: {message}", path.display())]
    Plot {
        /// The SVG file.
        path: PathBuf,
        /// What the plotting backend reported.
        message: String,
    },
}

/// Shorthand for results in the analysis module.
pub type Result<T, E = AnalysisError> = std::result::Result<T, E>;
