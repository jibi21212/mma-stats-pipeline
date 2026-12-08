use std::path::PathBuf;

/// Errors raised while opening or querying the database.
#[derive(Debug, thiserror::Error)]
pub enum DataError {
    /// The database file does not exist yet (the scraper has not run).
    #[error(
        "database not found at {}; run the scraper first to create it",
        .0.display()
    )]
    NotFound(PathBuf),

    /// SQLite could not open the file at `path`.
    #[error("could not open database {}: {source}", path.display())]
    Open {
        /// The file that failed to open.
        path: PathBuf,
        /// The underlying SQLite error.
        source: rusqlite::Error,
    },

    /// A query failed.
    #[error("database query failed: {0}")]
    Query(#[from] rusqlite::Error),
}

/// Convenience alias used throughout the crate.
pub type Result<T> = std::result::Result<T, DataError>;
