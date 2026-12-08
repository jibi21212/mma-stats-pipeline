//! `mma-cli predict`.

use anyhow::Result;
use mma_ml::method::WinMethod;
use mma_ml::prediction::{Prediction, SnapshotSelector, TaleOfTape, Verdict};
use mma_ml::predictor::Predictor;

use crate::location::Location;

/// Options for `predict`.
#[derive(Debug, clap::Args)]
pub struct Args {
    /// Fighter A.
    a: String,
    /// Fighter B.
    b: String,
    /// Which A: `current`, `prime`, a fight id, or a YYYY-MM-DD date.
    #[arg(long, default_value = "current")]
    as_of_a: SnapshotSelector,
    /// Which B: `current`, `prime`, a fight id, or a YYYY-MM-DD date.
    #[arg(long, default_value = "current")]
    as_of_b: SnapshotSelector,
    /// Print the prediction as JSON.
    #[arg(long)]
    json: bool,
}

/// Loads the predictor and prints one prediction.
pub fn run(location: &Location, args: &Args) -> Result<()> {
    let predictor = Predictor::load(&location.model()?, &location.database()?)?;
    let prediction = predictor.predict(&args.a, args.as_of_a, &args.b, args.as_of_b)?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&prediction)?);
    } else {
        print!("{}", render(&prediction));
    }
    Ok(())
}

/// The human-readable report.
fn render(p: &Prediction) -> String {
    let (a, b) = (&p.a.name, &p.b.name);
    let mut out = format!("\n{a}  vs  {b}\n{}\n", "-".repeat(a.len() + b.len() + 6));
    if p.a.snapshot_label != "current" || p.b.snapshot_label != "current" {
        out += &format!(
            "snapshot: {a} = {}  |  {b} = {}\n",
            p.a.snapshot_label, p.b.snapshot_label
        );
    }
    match &p.verdict {
        Verdict::Refused { reason, .. } => out += &format!("REFUSED: {reason}\n"),
        Verdict::Allowed {
            prob_a,
            prob_b,
            low_confidence,
            methods,
            ..
        } => {
            out += &format!(
                "P({a} wins) = {:.1}%\nP({b} wins) = {:.1}%\n",
                prob_a * 100.0,
                prob_b * 100.0
            );
            if *low_confidence {
                out += "(low confidence: unknown weight class or a thin career)\n";
            }
            out += &render_outcomes(a, b, &methods.a, &methods.b);
            out += &render_tale(a, b, &p.a.tale, &p.b.tale);
            out += &format!(
                "\n(model: {}; held-out test accuracy {:.1}%)\n",
                p.model,
                p.test_accuracy * 100.0
            );
        }
    }
    out
}

fn render_outcomes(
    a: &str,
    b: &str,
    methods_a: &mma_ml::method::MethodProbabilities,
    methods_b: &mma_ml::method::MethodProbabilities,
) -> String {
    let mut outcomes: Vec<(f64, String)> = WinMethod::ALL
        .iter()
        .flat_map(|&m| {
            [
                (methods_a.get(m), format!("{a} by {}", m.label())),
                (methods_b.get(m), format!("{b} by {}", m.label())),
            ]
        })
        .collect();
    outcomes.sort_by(|x, y| y.0.total_cmp(&x.0));
    // Widen for long names so the percentages stay in one column.
    let width = outcomes
        .iter()
        .map(|(_, label)| label.chars().count() + 2)
        .fold(34, usize::max);
    let mut out = String::from("\nHow it ends (every outcome, summing to 100%):\n");
    for (i, (p, label)) in outcomes.iter().enumerate() {
        let tag = if i == 0 { "  <- most likely" } else { "" };
        out += &format!("  {label:<width$}{:>6.1}%{tag}\n", p * 100.0);
    }
    out
}

fn render_tale(a: &str, b: &str, ta: &TaleOfTape, tb: &TaleOfTape) -> String {
    let opt = |v: Option<f64>| v.map_or_else(|| "-".to_string(), |x| x.to_string());
    let rows: [(&str, String, String); 9] = [
        ("elo", ta.elo.to_string(), tb.elo.to_string()),
        ("age", opt(ta.age), opt(tb.age)),
        ("record", ta.record.clone(), tb.record.clone()),
        ("reach_in", opt(ta.reach_in), opt(tb.reach_in)),
        ("height_in", opt(ta.height_in), opt(tb.height_in)),
        (
            "stance",
            ta.stance.clone().unwrap_or_else(|| "-".into()),
            tb.stance.clone().unwrap_or_else(|| "-".into()),
        ),
        (
            "recent_winrate",
            ta.recent_winrate.to_string(),
            tb.recent_winrate.to_string(),
        ),
        (
            "form_delta",
            ta.form_delta.to_string(),
            tb.form_delta.to_string(),
        ),
        (
            "layoff_days",
            ta.layoff_days.to_string(),
            tb.layoff_days.to_string(),
        ),
    ];
    let short = |s: &str| s.chars().take(18).collect::<String>();
    let mut out = format!(
        "\nTale of the tape:\n{:<16}{:>20}{:>20}\n",
        "stat",
        short(a),
        short(b)
    );
    for (stat, va, vb) in rows {
        out += &format!("{stat:<16}{va:>20}{vb:>20}\n");
    }
    out
}
