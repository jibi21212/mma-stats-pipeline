//! `mma-cli`: train and query the fight predictor from the command line.

mod commands;
mod location;

use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::location::Location;

/// UFC stats tools: fight-outcome predictor and data utilities.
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
    Train(commands::train::Args),
    /// Predict the winner and method of a hypothetical fight.
    Predict(commands::predict::Args),
    /// List a fighter's career snapshots (selectable with --as-of-a/--as-of-b).
    Timeline(commands::timeline::Args),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Train(args) => commands::train::run(&cli.location, &args),
        Command::Predict(args) => commands::predict::run(&cli.location, &args),
        Command::Timeline(args) => commands::timeline::run(&cli.location, &args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
