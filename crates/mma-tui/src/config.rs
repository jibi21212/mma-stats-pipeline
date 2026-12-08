//! Runtime configuration: where the database and trained model live, and how
//! to launch the Go scraper.
//!
//! `load()` walks up from the current directory to the checkout root (see
//! [`checkout_root`]) and derives every path from it via [`DataPaths`]. The
//! database need not exist yet: the first scrape creates it.
//!
//! ENV OVERRIDES (all optional). They let the TUI run against a temporary
//! database, model and stub scraper for hermetic end-to-end tests:
//! - `MMA_DB`: the SQLite database, used verbatim.
//! - `MMA_MODEL`: the trained predictor file, used verbatim.
//! - `MMA_SCRAPER`: a single scraper executable; the usual flags (`--full` /
//!   `--limit` / `--rate`) are still appended and a stub may ignore them.

use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::Result;
use mma_data::DataPaths;

/// How the Go scraper should be invoked.
///
/// Prefer a prebuilt binary that is up to date with the Go sources; otherwise
/// fall back to `go run .` inside `scraper-go/`. `MMA_SCRAPER` resolves to a [`ScraperLaunch::Binary`].
#[derive(Debug, Clone, PartialEq)]
pub enum ScraperLaunch {
    /// A prebuilt scraper binary to execute directly.
    Binary(PathBuf),
    /// Run `go run .` with this directory as the working dir.
    GoRun { dir: PathBuf },
}

/// Fully-resolved configuration for one TUI session.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Checkout root (see [`checkout_root`]).
    pub repo_root: PathBuf,
    /// Read-only SQLite DB: `$MMA_DB`, else `<repo>/data/ufc.db`.
    pub db_path: PathBuf,
    /// Trained predictor: `$MMA_MODEL`, else `<repo>/data/predictor.json`.
    pub model_path: PathBuf,
    /// Working directory for the scraper: `<repo>/scraper-go`.
    pub scraper_dir: PathBuf,
    /// How to launch the scraper.
    pub scraper: ScraperLaunch,
}

/// Snapshot of the environment variables that influence configuration.
///
/// Captured once and threaded through the PURE resolver so tests can inject
/// values without mutating the process environment. `None` means unset (an
/// empty string counts as unset).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EnvVars {
    /// `$MMA_DB`: verbatim database path.
    pub mma_db: Option<OsString>,
    /// `$MMA_MODEL`: verbatim model path.
    pub mma_model: Option<OsString>,
    /// `$MMA_SCRAPER`: single-executable scraper override.
    pub mma_scraper: Option<OsString>,
}

impl EnvVars {
    /// Reads the override variables from the process environment.
    pub fn from_process() -> EnvVars {
        EnvVars {
            mma_db: non_empty_var("MMA_DB"),
            mma_model: non_empty_var("MMA_MODEL"),
            mma_scraper: non_empty_var("MMA_SCRAPER"),
        }
    }
}

/// Read `name` from the environment, returning `None` if unset or empty.
fn non_empty_var(name: &str) -> Option<OsString> {
    env::var_os(name).filter(|v| !v.is_empty())
}

impl Config {
    /// Locates the checkout and resolves every path, honouring the env
    /// overrides (see the module docs).
    pub fn load() -> Result<Config> {
        let repo_root = checkout_root(&env::current_dir()?);
        Ok(Self::resolve(repo_root, &EnvVars::from_process()))
    }

    /// The DEFAULT DB path for this checkout: `<repo>/data/ufc.db`.
    ///
    /// When the active [`db_path`](Self::db_path) differs (e.g. `$MMA_DB`), the
    /// scraper is told where to write via `--db`; see `src/scraper.rs`.
    pub fn default_db_path(&self) -> PathBuf {
        DataPaths::at(&self.repo_root).database()
    }

    /// PURE resolver: a `Config` from a checkout root plus an explicit
    /// [`EnvVars`] snapshot.
    pub fn resolve(repo_root: PathBuf, env: &EnvVars) -> Config {
        let paths = DataPaths::at(&repo_root);
        let scraper_dir = repo_root.join("scraper-go");
        Config {
            db_path: env
                .mma_db
                .as_ref()
                .map_or_else(|| paths.database(), PathBuf::from),
            model_path: env
                .mma_model
                .as_ref()
                .map_or_else(|| paths.model(), PathBuf::from),
            scraper: resolve_scraper(&scraper_dir, env.mma_scraper.as_deref()),
            scraper_dir,
            repo_root,
        }
    }
}

/// The checkout `start` belongs to: the nearest ancestor holding
/// `data/ufc.db`, else (nothing scraped yet) the nearest one holding the
/// sources, else `start` itself.
fn checkout_root(start: &Path) -> PathBuf {
    if let Some(paths) = DataPaths::discover(start) {
        return paths.root().to_path_buf();
    }
    start
        .ancestors()
        .find(|dir| dir.join("scraper-go").is_dir() && dir.join("Cargo.toml").is_file())
        .unwrap_or(start)
        .to_path_buf()
}

/// Resolve how to launch the scraper: `$MMA_SCRAPER` verbatim, else a
/// prebuilt binary in `scraper-go/` no older than its sources, else `go run .`.
fn resolve_scraper(scraper_dir: &Path, mma_scraper: Option<&std::ffi::OsStr>) -> ScraperLaunch {
    if let Some(exe) = mma_scraper {
        return ScraperLaunch::Binary(PathBuf::from(exe));
    }
    let sources_changed = newest_source_change(scraper_dir);
    for name in ["scraper-go", "scraper", "scraper-go.bin"] {
        let candidate = scraper_dir.join(name);
        if is_executable_file(&candidate) && modified(&candidate) >= sources_changed {
            return ScraperLaunch::Binary(candidate);
        }
    }
    ScraperLaunch::GoRun {
        dir: scraper_dir.to_path_buf(),
    }
}

/// When the scraper's build inputs under `dir` last changed.
fn newest_source_change(dir: &Path) -> Option<SystemTime> {
    let entries = std::fs::read_dir(dir).ok()?;
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if entry.file_type().ok()?.is_dir() {
                newest_source_change(&path)
            } else if is_build_input(&path) {
                modified(&path)
            } else {
                None
            }
        })
        .max()
}

/// Go sources, the module files and the embedded SQL schema.
fn is_build_input(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext == "go" || ext == "sql")
        || path
            .file_name()
            .is_some_and(|name| name == "go.mod" || name == "go.sum")
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// True if `path` is a regular file (and, on Unix, has an execute bit set).
fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_live_under_the_checkout_data_directory() {
        let root = PathBuf::from("/tmp/repo");
        let cfg = Config::resolve(root.clone(), &EnvVars::default());
        assert_eq!(cfg.db_path, root.join("data/ufc.db"));
        assert_eq!(cfg.model_path, root.join("data/predictor.json"));
        assert_eq!(cfg.default_db_path(), cfg.db_path);
        assert_eq!(cfg.scraper_dir, root.join("scraper-go"));
    }

    #[test]
    fn a_checkout_without_a_database_is_found_by_its_sources() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let nested = root.join("crates/mma-tui");
        std::fs::create_dir_all(&nested).unwrap();
        // A crate manifest alone is not the checkout.
        std::fs::write(nested.join("Cargo.toml"), "").unwrap();
        assert_eq!(checkout_root(&nested), nested);

        std::fs::create_dir_all(root.join("scraper-go")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "").unwrap();
        assert_eq!(checkout_root(&nested), root);

        // A scraped database wins over the source layout.
        std::fs::create_dir_all(nested.join("data")).unwrap();
        std::fs::write(nested.join("data/ufc.db"), "").unwrap();
        assert_eq!(checkout_root(&nested), nested);
    }

    #[test]
    fn scraper_falls_back_to_go_run_without_a_binary() {
        let root = PathBuf::from("/definitely/not/a/real/repo");
        let cfg = Config::resolve(root.clone(), &EnvVars::default());
        assert_eq!(
            cfg.scraper,
            ScraperLaunch::GoRun {
                dir: root.join("scraper-go")
            }
        );
    }

    /// Writes an executable file under `dir`, last modified `secs` after the
    /// epoch.
    #[cfg(unix)]
    fn file_at(dir: &Path, name: &str, secs: u64) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&path).unwrap();
        file.set_permissions(std::fs::Permissions::from_mode(0o755))
            .unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn a_binary_newer_than_its_sources_is_used() {
        let dir = tempfile::tempdir().unwrap();
        file_at(dir.path(), "main.go", 100);
        file_at(dir.path(), "go.mod", 100);
        file_at(dir.path(), "README.md", 300);
        let binary = file_at(dir.path(), "scraper", 200);
        assert_eq!(
            resolve_scraper(dir.path(), None),
            ScraperLaunch::Binary(binary)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_binary_older_than_any_build_input_is_skipped() {
        for input in [
            "main.go",
            "go.mod",
            "go.sum",
            "internal/scrape/pool.go",
            "internal/store/schema.sql",
        ] {
            let dir = tempfile::tempdir().unwrap();
            file_at(dir.path(), "scraper", 200);
            file_at(dir.path(), input, 300);
            assert_eq!(
                resolve_scraper(dir.path(), None),
                ScraperLaunch::GoRun {
                    dir: dir.path().to_path_buf()
                },
                "{input}"
            );
            assert_eq!(
                resolve_scraper(dir.path(), Some("/bin/stub".as_ref())),
                ScraperLaunch::Binary(PathBuf::from("/bin/stub")),
                "the override wins"
            );
        }
    }

    #[test]
    fn every_override_applies_independently() {
        let root = PathBuf::from("/tmp/repo");
        let env = EnvVars {
            mma_db: Some("/data/test.db".into()),
            mma_model: Some("/data/model.json".into()),
            mma_scraper: Some("/bin/stub_scraper.sh".into()),
        };
        let cfg = Config::resolve(root.clone(), &env);
        assert_eq!(cfg.db_path, PathBuf::from("/data/test.db"));
        assert_eq!(cfg.model_path, PathBuf::from("/data/model.json"));
        assert_eq!(
            cfg.scraper,
            ScraperLaunch::Binary(PathBuf::from("/bin/stub_scraper.sh"))
        );
        // The default DB path still points into the checkout, so the scraper
        // knows the override is in effect.
        assert_ne!(cfg.default_db_path(), cfg.db_path);
    }
}
