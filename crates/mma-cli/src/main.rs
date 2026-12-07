//! `mma-cli`: train and query the fight predictor and analyse fighter styles
//! from the command line.

mod commands;
mod location;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::location::Location;

/// UFC stats tools: fight-outcome predictor and fighter-style analysis.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    #[command(flatten)]
    location: Location,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Train both models on a temporal split, keep the better one and save it.
    Train,
    /// Predict the winner and method of a hypothetical fight.
    Predict(commands::predict::Args),
    /// List a fighter's career snapshots (selectable with --as-of-a/--as-of-b).
    Timeline(commands::timeline::Args),
    /// Cluster fighters into style archetypes and mine stat relationships.
    Analyze(commands::analyze::Args),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Train => commands::train::run(&cli.location),
        Command::Predict(args) => commands::predict::run(&cli.location, &args),
        Command::Timeline(args) => commands::timeline::run(&cli.location, &args),
        Command::Analyze(args) => commands::analyze::run(&cli.location, &args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
