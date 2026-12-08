//! `mma-cli verify`: a read-only health and integrity report for the database.

use anyhow::Result;
use mma_data::{Database, IntegrityReport};

use crate::location::Location;

/// Prints the report and returns whether every check passed.
pub fn run(location: &Location) -> Result<bool> {
    let path = location.database()?;
    let report = IntegrityReport::run(&Database::open(&path)?)?;
    println!("database: {}\n", path.display());

    println!("== row counts ==");
    for (table, count) in report.table_counts() {
        println!("  {table:<13} {count:>9}");
    }

    let c = &report.coverage;
    println!("\n== coverage ==");
    println!(
        "  fighters with career stats : {:>9}",
        c.fighters_with_career_stats
    );
    println!(
        "  fighters with round data   : {:>9}",
        c.fighters_with_round_data
    );
    println!("  champions (title winners)  : {:>9}", c.champions);
    println!(
        "  event date range           : {} .. {}",
        c.first_event.as_deref().unwrap_or("-"),
        c.last_event.as_deref().unwrap_or("-")
    );

    println!("\n== integrity ==");
    for check in &report.checks {
        let tag = if check.passed { "PASS" } else { "FAIL" };
        match &check.detail {
            Some(detail) => println!("  [{tag}] {}  ({detail})", check.name),
            None => println!("  [{tag}] {}", check.name),
        }
    }

    let passed = report.passed();
    println!(
        "\n{}",
        if passed {
            "ALL CHECKS PASSED"
        } else {
            "SOME CHECKS FAILED"
        }
    );
    println!(
        "\nTo confirm the database is current against the live site, run an incremental pass:"
    );
    println!("  cd scraper-go && go run . --events-only");
    println!(
        "  (new=0 and 'reached already-stored ... stopping' means every listed event is stored)"
    );
    Ok(passed)
}
