//! The per-fighter style matrix that clustering and relationship mining share.
//!
//! One row per fighter, one column per [`STYLE_FEATURES`] entry. Unlike the
//! predictor's features this deliberately uses the whole-career averages from
//! the `fighters` table: the analysis describes who fighters *are*, it never
//! predicts a past result, so there is nothing to leak.

use std::collections::HashMap;

use mma_data::{Fight, Fighter, RoundStat};

use super::error::{AnalysisError, Result};
use crate::history::labelled_bouts;
use crate::method::WinMethod;
use crate::stats;

/// Number of style features.
pub const N_STYLE: usize = 20;

/// A fighter's values, aligned with [`STYLE_FEATURES`].
pub type StyleRow = [f64; N_STYLE];

/// One style feature: its column name and how to describe a cluster that sits
/// well above or below the others on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleFeature {
    /// Column name, used in CSV headers and rule items.
    pub name: &'static str,
    /// Phrase for a cluster far above average.
    pub high: &'static str,
    /// Phrase for a cluster far below average.
    pub low: &'static str,
}

const fn feature(name: &'static str, high: &'static str, low: &'static str) -> StyleFeature {
    StyleFeature { name, high, low }
}

/// Every style feature, in column order: the eight career averages, three
/// physical attributes, two record rates and seven per-round aggregates.
pub const STYLE_FEATURES: [StyleFeature; N_STYLE] = [
    feature("slpm", "high-volume striker", "low-output striker"),
    feature("str_acc", "accurate striker", "inaccurate striker"),
    feature("sapm", "gets hit a lot", "hard to hit"),
    feature(
        "str_def",
        "strong striking defense",
        "leaky striking defense",
    ),
    feature(
        "td_avg",
        "takedown-heavy grappler",
        "rarely shoots takedowns",
    ),
    feature("td_acc", "efficient takedowns", "inefficient takedowns"),
    feature("td_def", "strong takedown defense", "weak takedown defense"),
    feature("sub_avg", "submission hunter", "rarely submits"),
    feature("height_in", "tall", "short"),
    feature("reach_in", "rangy", "short reach"),
    feature("weight_lbs", "heavier", "lighter"),
    feature("win_rate", "high win rate", "low win rate"),
    feature("finish_rate", "finisher", "decision-prone"),
    feature(
        "avg_sig_str_landed",
        "heavy significant-strike output",
        "light strike output",
    ),
    feature("head_share", "head-hunter", "avoids the head"),
    feature("body_share", "body-work specialist", "ignores the body"),
    feature("leg_share", "leg-kick specialist", "ignores the legs"),
    feature(
        "avg_control_time",
        "control-time dominant",
        "little control time",
    ),
    feature("knockdown_rate", "knockdown threat", "few knockdowns"),
    feature(
        "sub_attempt_rate",
        "active submission attempts",
        "few submission attempts",
    ),
];

/// The career-average columns, which the missing-data filter inspects.
const CAREER_COLUMNS: std::ops::Range<usize> = 0..8;
/// Index of `finish_rate`, which is `0` (not imputed) for fighters with no wins.
const FINISH_RATE: usize = 12;

/// Which fighters are solid enough to describe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StyleFilter {
    /// Minimum recorded bouts (wins + losses + draws + no-contests). Fewer
    /// bouts make career averages and the win rate noise.
    pub min_fights: i64,
    /// Drop a fighter when more than this fraction of the eight career
    /// averages is missing; such rows would be mostly imputed.
    pub max_missing_career: f64,
    /// Keep only fighters with per-round data. Without it their round columns
    /// are all imputed to the median, and those fighters form one dense blob
    /// that dominates the clustering.
    pub require_round_data: bool,
}

impl Default for StyleFilter {
    fn default() -> Self {
        Self {
            min_fights: 5,
            max_missing_career: 0.5,
            require_round_data: true,
        }
    }
}

/// The finished feature matrix: complete (no missing values), one row per
/// kept fighter, in the order the fighters were given.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleMatrix {
    names: Vec<String>,
    rows: Vec<StyleRow>,
}

impl StyleMatrix {
    /// Builds the matrix from raw table rows, filters weak rows, then fills
    /// any remaining gaps with the column median of the kept fighters.
    pub fn build(
        fighters: &[Fighter],
        fights: &[Fight],
        rounds: &[RoundStat],
        filter: &StyleFilter,
    ) -> Result<Self> {
        if fighters.is_empty() {
            return Err(AnalysisError::NoFighters);
        }
        let finishes = finish_rates(fights);
        let round_totals = round_totals(rounds);
        let kept: Vec<(String, [Option<f64>; N_STYLE])> = fighters
            .iter()
            .filter(|f| passes(f, filter, &round_totals))
            .map(|f| (f.name.clone(), raw_row(f, &finishes, &round_totals)))
            .collect();
        if kept.len() < 2 {
            return Err(AnalysisError::TooFewFighters {
                kept: kept.len(),
                min_fights: filter.min_fights,
                round_data: if filter.require_round_data {
                    ", per-round data present"
                } else {
                    ""
                },
            });
        }
        let (names, raw): (Vec<String>, Vec<_>) = kept.into_iter().unzip();
        Ok(Self {
            names,
            rows: impute_medians(&raw),
        })
    }

    /// Wraps already complete rows (used by tests and callers with their own
    /// feature source).
    pub fn from_rows(names: Vec<String>, rows: Vec<StyleRow>) -> Self {
        assert_eq!(names.len(), rows.len(), "one name per row");
        Self { names, rows }
    }

    /// Fighter names, one per row.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The rows.
    pub fn rows(&self) -> &[StyleRow] {
        &self.rows
    }

    /// Number of fighters.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are no fighters (never true for a built matrix).
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// One feature's values across all fighters.
    pub fn column(&self, feature: usize) -> Vec<f64> {
        self.rows.iter().map(|r| r[feature]).collect()
    }

    /// The rows as growable vectors, the shape the numeric routines take.
    pub fn to_points(&self) -> Vec<Vec<f64>> {
        self.rows.iter().map(|r| r.to_vec()).collect()
    }
}

/// Wins and finishes per fighter, over decisive results only.
#[derive(Debug, Default, Clone, Copy)]
struct FinishCount {
    wins: u32,
    finishes: u32,
}

/// The share of each fighter's decisive wins that ended by KO/TKO or
/// submission. Draws, no-contests, overturns and unplayed bouts are ignored
/// (the same definition of a decisive win the predictor uses).
fn finish_rates(fights: &[Fight]) -> HashMap<String, f64> {
    let mut counts: HashMap<String, FinishCount> = HashMap::new();
    for bout in labelled_bouts(fights) {
        let count = counts.entry(bout.winner).or_default();
        count.wins += 1;
        if matches!(bout.method, Some(WinMethod::KoTko | WinMethod::Submission)) {
            count.finishes += 1;
        }
    }
    counts
        .into_iter()
        .map(|(name, c)| (name, f64::from(c.finishes) / f64::from(c.wins)))
        .collect()
}

/// Per-fighter sums over every stored round.
#[derive(Debug, Default, Clone, Copy)]
struct RoundTotals {
    rounds: u32,
    sig_str_landed: i64,
    head: i64,
    body: i64,
    leg: i64,
    control_time: i64,
    knockdowns: i64,
    sub_attempts: i64,
}

impl RoundTotals {
    fn add(&mut self, r: &RoundStat) {
        self.rounds += 1;
        self.sig_str_landed += r.sig_str_landed;
        self.head += r.head_landed;
        self.body += r.body_landed;
        self.leg += r.leg_landed;
        self.control_time += r.control_time;
        self.knockdowns += r.knockdowns;
        self.sub_attempts += r.sub_attempts;
    }

    /// Per-round means, then the share of landed strikes by target (all `0`
    /// when no target strike landed).
    fn features(&self) -> [f64; 7] {
        let per_round = |total: i64| total as f64 / f64::from(self.rounds);
        let targets = (self.head + self.body + self.leg) as f64;
        let share = |part: i64| {
            if targets > 0.0 {
                part as f64 / targets
            } else {
                0.0
            }
        };
        [
            per_round(self.sig_str_landed),
            share(self.head),
            share(self.body),
            share(self.leg),
            per_round(self.control_time),
            per_round(self.knockdowns),
            per_round(self.sub_attempts),
        ]
    }
}

fn round_totals(rounds: &[RoundStat]) -> HashMap<String, RoundTotals> {
    let mut totals: HashMap<String, RoundTotals> = HashMap::new();
    for round in rounds {
        if let Some(name) = round.fighter_name.as_deref() {
            totals.entry(name.to_owned()).or_default().add(round);
        }
    }
    totals
}

fn career_values(f: &Fighter) -> [Option<f64>; 8] {
    [
        f.slpm, f.str_acc, f.sapm, f.str_def, f.td_avg, f.td_acc, f.td_def, f.sub_avg,
    ]
}

fn passes(f: &Fighter, filter: &StyleFilter, rounds: &HashMap<String, RoundTotals>) -> bool {
    let career = career_values(f);
    let missing = career.iter().filter(|v| v.is_none()).count() as f64 / career.len() as f64;
    f.total_bouts() >= filter.min_fights
        && missing <= filter.max_missing_career
        && (!filter.require_round_data || rounds.contains_key(&f.name))
}

/// A fighter's row before imputation; `None` marks a missing value.
fn raw_row(
    f: &Fighter,
    finishes: &HashMap<String, f64>,
    rounds: &HashMap<String, RoundTotals>,
) -> [Option<f64>; N_STYLE] {
    let total = f.total_bouts();
    let win_rate = (total > 0).then(|| f.wins as f64 / total as f64);
    // A fighter with no decisive wins has genuinely finished nobody.
    let finish_rate = Some(finishes.get(&f.name).copied().unwrap_or(0.0));
    let round = rounds.get(&f.name).map(RoundTotals::features);

    let mut row = [None; N_STYLE];
    row[CAREER_COLUMNS].copy_from_slice(&career_values(f));
    row[8] = f.height_in.map(|v| v as f64);
    row[9] = f.reach_in.map(|v| v as f64);
    row[10] = f.weight_lbs.map(|v| v as f64);
    row[11] = win_rate;
    row[FINISH_RATE] = finish_rate;
    for (slot, value) in row[13..].iter_mut().enumerate() {
        *value = round.map(|r| r[slot]);
    }
    row
}

/// Fills each missing value with its column's median over the kept rows, so a
/// gap reads as "typical" rather than "zero". A column with no observed value
/// at all becomes `0`.
fn impute_medians(raw: &[[Option<f64>; N_STYLE]]) -> Vec<StyleRow> {
    let medians: StyleRow = std::array::from_fn(|col| {
        let observed: Vec<f64> = raw.iter().filter_map(|r| r[col]).collect();
        stats::median(&observed).unwrap_or(0.0)
    });
    raw.iter()
        .map(|r| std::array::from_fn(|col| r[col].unwrap_or(medians[col])))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn feature_table_is_aligned_with_the_fixed_indices() {
        assert_eq!(STYLE_FEATURES[FINISH_RATE].name, "finish_rate");
        assert_eq!(STYLE_FEATURES[11].name, "win_rate");
        assert_eq!(STYLE_FEATURES[13].name, "avg_sig_str_landed");
        assert_eq!(STYLE_FEATURES[CAREER_COLUMNS.end - 1].name, "sub_avg");
        let names: HashSet<_> = STYLE_FEATURES.iter().map(|f| f.name).collect();
        assert_eq!(names.len(), N_STYLE, "names are unique");
    }

    #[test]
    fn medians_fill_gaps_and_empty_columns_become_zero() {
        let mut a = [Some(1.0); N_STYLE];
        let mut b = [Some(3.0); N_STYLE];
        let mut c = [Some(10.0); N_STYLE];
        a[0] = None;
        b[1] = None;
        for row in [&mut a, &mut b, &mut c] {
            row[2] = None;
        }
        let rows = impute_medians(&[a, b, c]);
        // Column 0 observed {3, 10}: median 6.5.
        assert_eq!(rows[0][0], 6.5);
        // Column 1 observed {1, 10}: median 5.5.
        assert_eq!(rows[1][1], 5.5);
        assert!(rows.iter().all(|r| r[2] == 0.0));
        assert_eq!(rows[2][3], 10.0);
    }

    #[test]
    fn round_features_are_per_round_means_and_target_shares() {
        let mut t = RoundTotals {
            rounds: 4,
            sig_str_landed: 40,
            head: 6,
            body: 3,
            leg: 1,
            control_time: 120,
            knockdowns: 2,
            sub_attempts: 1,
        };
        assert_eq!(t.features(), [10.0, 0.6, 0.3, 0.1, 30.0, 0.5, 0.25]);
        t.head = 0;
        t.body = 0;
        t.leg = 0;
        assert_eq!(t.features()[1..4], [0.0, 0.0, 0.0]);
    }
}
