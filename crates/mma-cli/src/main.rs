//! `mma-cli`: train and query the fight predictor, analyse fighter styles,
//! check the database and summarise scraper spans from the command line.

mod commands;
mod location;
mod spans;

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
    /// Check the database's health and integrity (exit status 1 if a check fails).
    Verify,
    /// Summarise scraper span dumps: latency percentiles and throughput.
    Spans(commands::spans::Args),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Train => commands::train::run(&cli.location).map(|()| true),
        Command::Predict(args) => commands::predict::run(&cli.location, &args).map(|()| true),
        Command::Timeline(args) => commands::timeline::run(&cli.location, &args).map(|()| true),
        Command::Analyze(args) => commands::analyze::run(&cli.location, &args).map(|()| true),
        Command::Verify => commands::verify::run(&cli.location),
        Command::Spans(args) => commands::spans::run(&args).map(|()| true),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
