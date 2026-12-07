//! `mma-cli analyze`: fighter archetypes and stat relationships.

use std::path::{Path, PathBuf};

use anyhow::Result;
use mma_data::Database;
use mma_ml::analysis::archetypes::ArchetypeConfig;
use mma_ml::analysis::{Analysis, AnalysisConfig, ClusterCount, StyleFilter, output};

use crate::location::Location;

/// Options for the style analysis.
#[derive(Debug, clap::Args)]
pub struct Args {
    /// Where to write the CSV tables and SVG charts (default: data/analysis).
    #[arg(long)]
    outdir: Option<PathBuf>,
    /// Number of archetypes, or `auto` to take the best silhouette score
    /// (which tends to collapse to 2, since fighter styles form a continuum).
    #[arg(long, default_value_t = ClusterCount::default())]
    k: ClusterCount,
    /// Smallest k in the silhouette/inertia sweep.
    #[arg(long, default_value_t = 2)]
    k_min: usize,
    /// Largest k in the silhouette/inertia sweep.
    #[arg(long, default_value_t = 8)]
    k_max: usize,
    /// Minimum recorded bouts for a fighter to be included.
    #[arg(long, default_value_t = StyleFilter::default().min_fights)]
    min_fights: i64,
    /// Include fighters with no per-round data (their round stats are imputed).
    #[arg(long)]
    all_fighters: bool,
}

impl Args {
    fn config(&self) -> AnalysisConfig {
        AnalysisConfig {
            filter: StyleFilter {
                min_fights: self.min_fights,
                require_round_data: !self.all_fighters,
                ..StyleFilter::default()
            },
            archetypes: ArchetypeConfig {
                clusters: self.k,
                sweep: self.k_min..=self.k_max,
                ..ArchetypeConfig::default()
            },
            ..AnalysisConfig::default()
        }
    }
}

/// Runs the analysis, writes every output and prints a short report.
pub fn run(location: &Location, args: &Args) -> Result<()> {
    let db_path = location.database()?;
    let outdir = location.analysis_dir(args.outdir.as_ref())?;
    println!("database : {}", db_path.display());
    println!("outdir   : {}", outdir.display());
    println!();

    let db = Database::open(&db_path)?;
    let analysis = Analysis::from_database(&db, &args.config())?;
    print_summary(&analysis, args.k);
    let written = output::write_all(&analysis, &outdir)?;
    print_outputs(&written);
    print_archetypes(&analysis);
    Ok(())
}

fn print_summary(analysis: &Analysis, requested: ClusterCount) {
    let a = &analysis.archetypes;
    println!(
        "[1/3] Feature matrix: {} fighters x {} features.",
        analysis.matrix.len(),
        mma_ml::analysis::style::N_STYLE
    );
    println!(
        "[2/3] Archetypes: k={} ({} PCA components, {:.1}% variance retained; best silhouette at k={}).",
        a.k,
        a.components,
        a.explained_variance * 100.0,
        a.silhouette_k
    );
    if requested == ClusterCount::Auto && a.k <= 2 {
        println!(
            "      hint: the silhouette curve is flat for fighter stats (styles are a continuum); \
             try --k 6 for finer archetypes."
        );
    }
    println!(
        "[3/3] Relationships: {} association rules above thresholds.",
        analysis.rules.len()
    );
}

fn print_outputs(written: &[PathBuf]) {
    let cwd = std::env::current_dir().ok();
    println!();
    println!("Outputs written:");
    for path in written {
        let shown = cwd
            .as_deref()
            .and_then(|dir| path.strip_prefix(dir).ok())
            .unwrap_or(path);
        println!("  - {}", Path::new(shown).display());
    }
}

fn print_archetypes(analysis: &Analysis) {
    println!();
    println!("Suggested archetypes:");
    for p in &analysis.archetypes.profiles {
        println!("  cluster {} (n={}): {}", p.cluster, p.size, p.label);
    }
}
