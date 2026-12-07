//! Resolving the database and model paths from flags or the checkout.

use std::path::PathBuf;

use anyhow::{Context, Result};
use mma_data::DataPaths;

/// Where to find the database and the trained model.
#[derive(Debug, clap::Args)]
pub struct Location {
    /// The SQLite database (default: data/ufc.db in the enclosing checkout).
    #[arg(long, global = true, env = "MMA_DB")]
    db: Option<PathBuf>,
    /// The trained model (default: data/predictor.json in the enclosing checkout).
    #[arg(long, global = true, env = "MMA_MODEL")]
    model: Option<PathBuf>,
}

impl Location {
    /// The database path.
    pub fn database(&self) -> Result<PathBuf> {
        self.resolve(self.db.as_ref(), DataPaths::database)
    }

    /// The model path.
    pub fn model(&self) -> Result<PathBuf> {
        self.resolve(self.model.as_ref(), DataPaths::model)
    }

    fn resolve(&self, explicit: Option<&PathBuf>, default: impl Fn(&DataPaths) -> PathBuf) -> Result<PathBuf> {
        if let Some(path) = explicit {
            return Ok(path.clone());
        }
        let cwd = std::env::current_dir().context("reading the current directory")?;
        let paths = DataPaths::discover(&cwd).with_context(|| {
            format!(
                "no data/ufc.db found in {} or any parent; run the scraper first or pass --db",
                cwd.display()
            )
        })?;
        Ok(default(&paths))
    }
}
