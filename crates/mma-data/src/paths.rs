//! Where the shared files live inside a checkout.
//!
//! Everything sits under `<root>/data/`: the scraped database, the trained
//! predictor and the style-analysis outputs. The root is the nearest
//! ancestor directory that holds `data/ufc.db`.

use std::path::{Path, PathBuf};

/// The database file, relative to the root.
const DB: &str = "data/ufc.db";
/// The trained predictor, relative to the root.
const MODEL: &str = "data/predictor.json";
/// The style-analysis outputs, relative to the root.
const ANALYSIS: &str = "data/analysis";

/// Paths to the shared data files of one checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataPaths {
    root: PathBuf,
}

impl DataPaths {
    /// Paths under an explicit root.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Walks up from `start` to the first directory holding `data/ufc.db`.
    pub fn discover(start: &Path) -> Option<Self> {
        start
            .ancestors()
            .find(|dir| dir.join(DB).is_file())
            .map(Self::at)
    }

    /// The checkout root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The scraped database.
    pub fn database(&self) -> PathBuf {
        self.root.join(DB)
    }

    /// The trained predictor.
    pub fn model(&self) -> PathBuf {
        self.root.join(MODEL)
    }

    /// The directory the style analysis writes into.
    pub fn analysis_dir(&self) -> PathBuf {
        self.root.join(ANALYSIS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_the_nearest_root_from_a_subdirectory() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(dir.path().join("data")).unwrap();
        std::fs::write(dir.path().join(DB), b"").unwrap();

        let paths = DataPaths::discover(&nested).unwrap();
        assert_eq!(paths.root(), dir.path());
        assert_eq!(
            paths.model(),
            dir.path().join("data").join("predictor.json")
        );
        assert!(DataPaths::discover(Path::new("/")).is_none());
    }
}
