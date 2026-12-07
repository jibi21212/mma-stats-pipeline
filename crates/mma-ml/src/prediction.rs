//! What a prediction looks like: inputs (snapshot selectors) and outputs.

use std::fmt;
use std::str::FromStr;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::date::parse_iso_date;
use crate::history::{CareerEntry, Snapshot};
use crate::method::MethodSplit;
use crate::model::ModelKind;

/// Which version of a fighter to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotSelector {
    /// As of the most recent fight in the database.
    #[default]
    Current,
    /// At their computed prime (peak smoothed Elo plus win streak).
    Prime,
    /// Going into a specific fight.
    Fight(i64),
    /// Going into their last fight on or before a date.
    OnOrBefore(NaiveDate),
}

impl FromStr for SnapshotSelector {
    type Err = String;

    /// Parses `current` / `latest`, `prime`, an ISO date, or a fight id.
    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let s = raw.trim();
        match s.to_lowercase().as_str() {
            "" | "current" | "latest" => return Ok(Self::Current),
            "prime" => return Ok(Self::Prime),
            _ => {}
        }
        if let Some(day) = parse_iso_date(s) {
            return Ok(Self::OnOrBefore(day));
        }
        s.parse().map(Self::Fight).map_err(|_| {
            format!("expected 'current', 'prime', a YYYY-MM-DD date or a fight id, got {raw:?}")
        })
    }
}

/// Why a prediction could not be made at all.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PredictError {
    /// The name is not in the database.
    #[error("unknown fighter: {0}")]
    UnknownFighter(String),
    /// Both sides are the same fighter.
    #[error("a fighter cannot fight themselves")]
    SameFighter,
    /// The fighter has no fights, so no prime.
    #[error("{0} has no recorded fights, so no prime")]
    NoPrime(String),
    /// The fighter did not take part in that fight.
    #[error("{name} has no fight with id {fight_id}")]
    NoSuchFight {
        /// The fighter.
        name: String,
        /// The requested fight.
        fight_id: i64,
    },
    /// The fighter had not fought by that date.
    #[error("{name} had not fought on or before {date}")]
    NotYetFought {
        /// The fighter.
        name: String,
        /// The requested date.
        date: NaiveDate,
    },
}

/// A fighter's headline numbers, rounded for display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaleOfTape {
    /// Elo rating (1 dp).
    pub elo: f64,
    /// Age in years (1 dp).
    pub age: Option<f64>,
    /// `"W-L"`.
    pub record: String,
    /// Reach in inches.
    pub reach_in: Option<f64>,
    /// Height in inches.
    pub height_in: Option<f64>,
    /// Stance as stored.
    pub stance: Option<String>,
    /// Win rate over the last five fights (3 dp).
    pub recent_winrate: f64,
    /// Recent minus career win rate (3 dp).
    pub form_delta: f64,
    /// Days since the previous fight (whole days).
    pub layoff_days: f64,
    /// Divisions fought in, lightest first.
    pub divisions: Vec<String>,
}

impl TaleOfTape {
    /// Summarises a snapshot.
    pub fn from_snapshot(s: &Snapshot) -> Self {
        Self {
            elo: round_to(s.elo, 1),
            age: s.age_years.map(|a| round_to(a, 1)),
            record: s.record(),
            reach_in: s.reach_in,
            height_in: s.height_in,
            stance: s.stance.clone(),
            recent_winrate: round_to(s.recent_winrate, 3),
            form_delta: round_to(s.form_delta, 3),
            layoff_days: s.days_since_last.round(),
            divisions: s.divisions.iter().map(|d| d.name().to_string()).collect(),
        }
    }
}

/// Rounds the exact binary value, ties to even (Python's `round`). Scaling by a
/// power of ten first would introduce its own rounding error.
fn round_to(value: f64, places: usize) -> f64 {
    format!("{value:.places$}").parse().unwrap_or(value)
}

/// One side of a matchup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Corner {
    /// The fighter's name.
    pub name: String,
    /// Which snapshot was used, e.g. `"current"` or `"prime (2019-03-02)"`.
    pub snapshot_label: String,
    /// Headline numbers for that snapshot.
    pub tale: TaleOfTape,
}

/// The decision for a matchup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Verdict {
    /// The matchup is plausible; here are the odds.
    Allowed {
        /// `P(A wins)`.
        prob_a: f64,
        /// `P(B wins)`; always `1 - prob_a`.
        prob_b: f64,
        /// Unknown division or a low-confidence prime.
        low_confidence: bool,
        /// Division steps apart, when known.
        distance: Option<u8>,
        /// How each side would win.
        methods: MethodSplit,
    },
    /// The weight-class rules refuse this matchup.
    Refused {
        /// Why, in plain words.
        reason: String,
        /// Division steps apart, when comparable.
        distance: Option<u8>,
    },
}

/// A full prediction for "A vs B".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prediction {
    /// Fighter A.
    pub a: Corner,
    /// Fighter B.
    pub b: Corner,
    /// Odds, or the refusal.
    pub verdict: Verdict,
    /// The model that produced the odds.
    pub model: ModelKind,
    /// That model's test-period accuracy.
    pub test_accuracy: f64,
}

/// One selectable point in a fighter's career, without the heavy snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimelineEntry {
    /// Position in the career (0 = first fight).
    pub index: usize,
    /// The fight's id.
    pub fight_id: i64,
    /// The fight's date.
    pub date: NaiveDate,
    /// The opponent.
    pub opponent: String,
    /// Whether this fighter won that fight.
    pub won: bool,
    /// The raw weight class.
    pub weight_class: Option<String>,
    /// Record going in.
    pub record: String,
    /// Elo going in (1 dp).
    pub elo: f64,
    /// Win streak going in.
    pub win_streak: u32,
    /// Whether this entry is the computed prime.
    pub is_prime: bool,
}

impl TimelineEntry {
    /// Summarises a career entry.
    pub fn new(index: usize, entry: &CareerEntry, is_prime: bool) -> Self {
        Self {
            index,
            fight_id: entry.fight_id,
            date: entry.date,
            opponent: entry.opponent.clone(),
            won: entry.won,
            weight_class: entry.weight_class.clone(),
            record: entry.snapshot.record(),
            elo: round_to(entry.snapshot.elo, 1),
            win_streak: entry.snapshot.win_streak,
            is_prime,
        }
    }

    /// `"W"` or `"L"`.
    pub fn result(&self) -> &'static str {
        if self.won { "W" } else { "L" }
    }
}

impl fmt::Display for SnapshotSelector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Current => f.write_str("current"),
            Self::Prime => f.write_str("prime"),
            Self::Fight(id) => write!(f, "fight {id}"),
            Self::OnOrBefore(day) => write!(f, "{day}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectors_parse_every_form() {
        let parse = |s: &str| s.parse::<SnapshotSelector>();
        assert_eq!(parse(" Latest "), Ok(SnapshotSelector::Current));
        assert_eq!(parse("PRIME"), Ok(SnapshotSelector::Prime));
        assert_eq!(parse("1234"), Ok(SnapshotSelector::Fight(1234)));
        assert_eq!(
            parse("2019-03-02"),
            Ok(SnapshotSelector::OnOrBefore(
                NaiveDate::from_ymd_opt(2019, 3, 2).unwrap()
            ))
        );
        assert!(parse("last tuesday").is_err());
    }

    #[test]
    fn rounding_matches_display_precision() {
        assert_eq!(round_to(1534.26, 1), 1534.3);
        assert_eq!(round_to(0.33333, 3), 0.333);
        // Exact binary ties go to the even digit, as Python's `round` does:
        // round(0.0625, 3) == 0.062 and round(-0.3625 + 2**-54, 3) == -0.362.
        assert_eq!(round_to(0.0625, 3), 0.062);
        assert_eq!(round_to(0.4 - 0.7625, 3), -0.362);
    }
}
