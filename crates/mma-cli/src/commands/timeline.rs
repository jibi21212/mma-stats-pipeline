//! `mma-cli timeline`.

use anyhow::{Result, bail};
use mma_data::Database;
use mma_ml::history::FightHistory;
use mma_ml::prediction::TimelineEntry;

use crate::location::Location;

/// Options for `timeline`.
#[derive(Debug, clap::Args)]
pub struct Args {
    /// The fighter.
    name: String,
}

/// Prints every selectable career snapshot, marking the prime.
///
/// Only the database is needed: snapshots never depend on the model.
pub fn run(location: &Location, args: &Args) -> Result<()> {
    let history = FightHistory::load(&Database::open(&location.database()?)?)?;
    let Some(career) = history.career(&args.name) else {
        bail!("no decisive fights recorded for {:?}", args.name);
    };
    let prime = career.prime.map(|p| p.index);
    println!("\nCareer snapshots for {}:", args.name);
    for (i, entry) in career.entries.iter().enumerate() {
        let e = TimelineEntry::new(i, entry, Some(i) == prime);
        let star = if e.is_prime { "  *PRIME" } else { "" };
        println!(
            "  [{}] {}  {} vs {:<22} {:>7}  Elo {:>6.0}  streak {}{star}",
            e.fight_id,
            e.date,
            e.result(),
            e.opponent,
            e.record,
            e.elo,
            e.win_streak
        );
    }
    Ok(())
}
