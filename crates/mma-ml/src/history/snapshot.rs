//! A fighter's state as of a moment in time.

use std::collections::BTreeSet;

use crate::division::Division;
use crate::method::MethodRecord;

/// Everything known about a fighter *before* a given date.
///
/// Snapshots are produced by the career walk from prior fights only, so
/// using one as a feature never leaks the result of the fight it precedes.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// Elo rating going into the fight.
    pub elo: f64,
    /// Elo change over roughly the last five fights (0 with fewer than two).
    pub elo_momentum: f64,
    /// Age in years, when the date of birth is known.
    pub age_years: Option<f64>,
    /// Number of prior recorded fights.
    pub n_prior_fights: u32,
    /// Prior wins.
    pub wins: u32,
    /// Prior losses.
    pub losses: u32,
    /// Career win rate before this fight (0.5 for a debut).
    pub winrate_prior: f64,
    /// Win rate over the last five fights (0.5 for a debut).
    pub recent_winrate: f64,
    /// `recent_winrate - winrate_prior`: positive when trending up.
    pub form_delta: f64,
    /// Days since the previous fight (a fixed sentinel for a debut).
    pub days_since_last: f64,
    /// Fights in the 365 days before this one.
    pub fights_last_365: u32,
    /// Consecutive wins going into this fight.
    pub win_streak: u32,
    /// Reach in inches.
    pub reach_in: Option<f64>,
    /// Height in inches.
    pub height_in: Option<f64>,
    /// Whether the fighter is a southpaw.
    pub southpaw: bool,
    /// Stance as stored, for display.
    pub stance: Option<String>,
    /// Divisions fought in before this fight.
    pub divisions: BTreeSet<Division>,
    /// Prior wins and losses by method.
    pub methods: MethodRecord,
}

impl Snapshot {
    /// Whether this is the fighter's first recorded fight.
    pub fn is_debut(&self) -> bool {
        self.n_prior_fights == 0
    }

    /// The record as `"W-L"`.
    pub fn record(&self) -> String {
        format!("{}-{}", self.wins, self.losses)
    }
}
