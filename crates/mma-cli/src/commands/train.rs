//! `mma-cli train`.

use anyhow::Result;
use mma_ml::artifact::train_and_save;
use mma_ml::training::TrainingConfig;

use crate::location::Location;

/// Trains, saves the model and prints the hold-out report.
pub fn run(location: &Location) -> Result<()> {
    let db_path = location.database()?;
    let model_path = location.model()?;
    let saved = train_and_save(&db_path, &model_path, &TrainingConfig::default(), |stage| {
        eprintln!("... {stage}")
    })?;
    println!("{}", saved.report);
    println!("Saved model -> {}", model_path.display());
    println!("Fighters with a career snapshot: {}", saved.fighters);
    Ok(())
}
