//! `mma-cli spans`: latency percentiles and throughput from span dumps.

use std::path::PathBuf;

use anyhow::{Context, Result};

use crate::spans::{Grouping, Row, Span, load_counts, longest, parse_spans, summarize};

/// Arguments for `spans`.
#[derive(Debug, clap::Args)]
pub struct Args {
    /// JSONL span dumps, e.g. telemetry/runs/tui-scraper.jsonl.
    #[arg(required = true)]
    files: Vec<PathBuf>,
}

/// Reads the dumps and prints the summaries.
pub fn run(args: &Args) -> Result<()> {
    let mut spans: Vec<Span> = Vec::new();
    for path in &args.files {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let (parsed, warnings) = parse_spans(&path.display().to_string(), &text);
        for warning in warnings {
            eprintln!("warning: {warning}");
        }
        spans.extend(parsed);
    }
    println!("spans loaded: {}", spans.len());
    println!("percentiles: linear interpolation on duration_ns, shown in seconds");

    print_table("By span name", &summarize(&spans, Grouping::Name));
    print_table(
        "By etl.stage (extract/transform/load) or span name",
        &summarize(&spans, Grouping::Stage),
    );
    print_table(
        "By etl.stage/etl.unit",
        &summarize(&spans, Grouping::StageUnit),
    );
    print_loads(&spans);

    let fetches = spans.iter().filter(|s| s.name == "etl.extract").count();
    println!("\netl.extract spans (HTTP page fetches): {fetches}");
    Ok(())
}

fn print_table(title: &str, rows: &[Row]) {
    println!("\n{title}\n{}", "-".repeat(title.len()));
    println!(
        "{:<36} {:>8} {:>6} {:>14} {:>14} {:>14} {:>14}",
        "key", "n", "err", "p50_s", "p95_s", "min_s", "max_s"
    );
    for r in rows {
        println!(
            "{:<36} {:>8} {:>6} {:>14} {:>14} {:>14} {:>14}",
            r.key,
            r.count,
            r.errors,
            seconds(r.p50_ns),
            seconds(r.p95_ns),
            seconds(r.min_ns),
            seconds(r.max_ns)
        );
    }
}

fn print_loads(spans: &[Span]) {
    let counts = load_counts(spans);
    println!("\nETL record counts (from etl.load span attributes)");
    println!("  fighters_loaded: {}", counts.fighters);
    println!("  events_loaded: {}", counts.events);
    println!("  fights_loaded: {}", counts.fights);
    println!("  round_stats_loaded: {}", counts.round_stats);

    let Some(run) = longest(spans, "scraper.run") else {
        return;
    };
    let wall = run.duration_ns as f64 / 1e9;
    println!("\nscraper.run wall");
    println!("  duration_s: {}", seconds(run.duration_ns));
    println!("  trace_id:   {}", run.trace_id);
    if wall > 0.0 {
        for (label, n) in [
            ("fighters", counts.fighters),
            ("events", counts.events),
            ("fights", counts.fights),
            ("round_stats", counts.round_stats),
            ("all rows", counts.total()),
        ] {
            println!("  throughput {label}/s: {:.3}", n as f64 / wall);
        }
    }
}

fn seconds(ns: u64) -> String {
    format!("{:.6}", ns as f64 / 1e9)
}
