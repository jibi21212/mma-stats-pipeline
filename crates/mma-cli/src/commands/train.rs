//! `mma-cli train`.

use anyhow::{Context, Result};
use chrono::{NaiveDate, Utc};
use mma_data::Database;
use mma_ml::artifact::ModelArtifact;
use mma_ml::history::FightHistory;
use mma_ml::training::{TrainingConfig, train};

use crate::location::Location;

/// Options for `train`.
#[derive(Debug, clap::Args)]
pub struct Args {
    /// First day of the test period (fights before it train the model).
    #[arg(long, default_value_t = TrainingConfig::default_cutoff())]
    cutoff: NaiveDate,
}

/// Trains, prints the hold-out report and saves the model.
pub fn run(location: &Location, args: &Args) -> Result<()> {
    let db_path = location.database()?;
    let model_path = location.model()?;
    let db = Database::open(&db_path)?;
    let history = FightHistory::load(&db).context("loading fights")?;

    let config = TrainingConfig {
        test_cutoff: args.cutoff,
        ..TrainingConfig::default()
    };
    let model = train(&history, &config, |stage| eprintln!("... {stage}"))?;
    println!("{}", model.report);

    ModelArtifact::new(model, Utc::now()).save(&model_path)?;
    println!("Saved model -> {}", model_path.display());
    println!("Fighters with a career snapshot: {}", history.fighter_names().count());
    Ok(())
}
