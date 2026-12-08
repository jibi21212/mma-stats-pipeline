//! The running per-fighter state mutated by the chronological walk.

use std::collections::BTreeSet;

use chrono::{Days, NaiveDate};

use crate::date::{age_years, days_between};
use crate::division::Division;
use crate::history::profile::Profile;
use crate::history::snapshot::Snapshot;
use crate::method::{MethodRecord, WinMethod};

/// Elo rating every fighter starts from.
pub const ELO_START: f64 = 1500.0;
/// Elo K-factor: the maximum rating change from one fight.
pub const ELO_K: f64 = 32.0;
/// Layoff (days) assigned to a debut, where there is no previous fight.
pub const DEBUT_LAYOFF_DAYS: f64 = 365.0;
/// Fights considered "recent" for form and momentum.
const RECENT_FIGHTS: usize = 5;
/// Window for the activity feature.
const ACTIVITY_WINDOW_DAYS: u64 = 365;

/// Elo expected score (win probability) of a player rated `ra` against `rb`.
pub fn expected_score(ra: f64, rb: f64) -> f64 {
    1.0 / (1.0 + 10f64.powf((rb - ra) / 400.0))
}

/// What a fighter has done so far, updated after every fight.
#[derive(Debug, Clone)]
pub struct FighterRecord {
    elo: f64,
    /// Elo going into each prior fight, oldest first.
    elo_history: Vec<f64>,
    /// `true` for each prior win, oldest first.
    results: Vec<bool>,
    /// Date of each prior fight, oldest first.
    dates: Vec<NaiveDate>,
    divisions: BTreeSet<Division>,
    methods: MethodRecord,
}

impl Default for FighterRecord {
    fn default() -> Self {
        Self {
            elo: ELO_START,
            elo_history: Vec::new(),
            results: Vec::new(),
            dates: Vec::new(),
            divisions: BTreeSet::new(),
            methods: MethodRecord::default(),
        }
    }
}

impl FighterRecord {
    /// Current Elo rating.
    pub fn elo(&self) -> f64 {
        self.elo
    }

    /// Builds the snapshot as of `on`, using only fights recorded so far.
    pub fn snapshot(&self, profile: &Profile, on: NaiveDate) -> Snapshot {
        let n_prior = self.results.len();
        let wins = self.results.iter().filter(|&&won| won).count();
        let winrate_prior = ratio(wins, n_prior).unwrap_or(0.5);
        let recent = &self.results[n_prior.saturating_sub(RECENT_FIGHTS)..];
        let recent_winrate =
            ratio(recent.iter().filter(|&&won| won).count(), recent.len()).unwrap_or(0.5);

        Snapshot {
            elo: self.elo,
            elo_momentum: self.elo_momentum(),
            age_years: profile.born.map(|born| age_years(born, on)),
            n_prior_fights: count(n_prior),
            wins: count(wins),
            losses: count(n_prior - wins),
            winrate_prior,
            recent_winrate,
            form_delta: recent_winrate - winrate_prior,
            days_since_last: self
                .dates
                .last()
                .map_or(DEBUT_LAYOFF_DAYS, |&last| days_between(last, on) as f64),
            fights_last_365: self.fights_in_year_before(on),
            win_streak: count(self.results.iter().rev().take_while(|&&won| won).count()),
            reach_in: profile.reach_in,
            height_in: profile.height_in,
            southpaw: profile.is_southpaw(),
            stance: profile.stance.clone(),
            divisions: self.divisions.clone(),
            methods: self.methods,
        }
    }

    /// Records the outcome of a fight against an opponent rated `opponent_elo`.
    ///
    /// Must be called for both fighters with the ratings they had *before*
    /// the fight, so both updates use the same expected score.
    pub fn record_fight(&mut self, outcome: FightOutcome) {
        let expected = expected_score(self.elo, outcome.opponent_elo);
        let actual = if outcome.won { 1.0 } else { 0.0 };
        self.elo_history.push(self.elo);
        self.elo += ELO_K * (actual - expected);
        self.results.push(outcome.won);
        self.dates.push(outcome.date);
        self.divisions.extend(outcome.division);
        if let Some(method) = outcome.method {
            let tally = if outcome.won {
                &mut self.methods.wins
            } else {
                &mut self.methods.losses
            };
            tally.record(method);
        }
    }

    /// Elo now minus Elo about five fights ago (or at the first fight when the
    /// career is shorter). Zero until there are at least two prior fights.
    fn elo_momentum(&self) -> f64 {
        let history = &self.elo_history;
        if history.len() < 2 {
            return 0.0;
        }
        let reference = if history.len() >= RECENT_FIGHTS {
            history[history.len() - RECENT_FIGHTS]
        } else {
            history[0]
        };
        self.elo - reference
    }

    fn fights_in_year_before(&self, on: NaiveDate) -> u32 {
        // Saturates for dates within a year of the calendar's start.
        let window_start = on
            .checked_sub_days(Days::new(ACTIVITY_WINDOW_DAYS))
            .unwrap_or(NaiveDate::MIN);
        count(
            self.dates
                .iter()
                .filter(|&&d| d >= window_start && d < on)
                .count(),
        )
    }
}

/// One fight from a single fighter's point of view.
#[derive(Debug, Clone, Copy)]
pub struct FightOutcome {
    /// Whether this fighter won.
    pub won: bool,
    /// The opponent's rating before the fight.
    pub opponent_elo: f64,
    /// When it happened.
    pub date: NaiveDate,
    /// The division it was contested at, if known.
    pub division: Option<Division>,
    /// How it ended, if classifiable.
    pub method: Option<WinMethod>,
}

fn ratio(numerator: usize, denominator: usize) -> Option<f64> {
    (denominator > 0).then(|| numerator as f64 / denominator as f64)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        crate::date::parse_iso_date(s).unwrap()
    }

    fn outcome(won: bool, opponent_elo: f64, date: &str) -> FightOutcome {
        FightOutcome {
            won,
            opponent_elo,
            date: day(date),
            division: None,
            method: Some(WinMethod::KoTko),
        }
    }

    #[test]
    fn expected_score_is_symmetric() {
        let e = expected_score(1600.0, 1450.0);
        assert!((e + expected_score(1450.0, 1600.0) - 1.0).abs() < 1e-12);
        assert!((expected_score(1500.0, 1500.0) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn debut_snapshot_uses_neutral_defaults() {
        let snap = FighterRecord::default().snapshot(&Profile::default(), day("2020-01-01"));
        assert_eq!(snap.elo, ELO_START);
        assert_eq!(snap.n_prior_fights, 0);
        assert!(snap.is_debut());
        assert_eq!((snap.winrate_prior, snap.recent_winrate), (0.5, 0.5));
        assert_eq!(snap.days_since_last, DEBUT_LAYOFF_DAYS);
        assert_eq!(snap.elo_momentum, 0.0);
        assert_eq!(snap.age_years, None);
    }

    #[test]
    fn winning_raises_elo_and_tracks_streak_and_methods() {
        let mut record = FighterRecord::default();
        record.record_fight(outcome(true, ELO_START, "2020-01-01"));
        assert!((record.elo() - (ELO_START + ELO_K / 2.0)).abs() < 1e-12);
        record.record_fight(outcome(true, ELO_START, "2020-06-01"));

        let snap = record.snapshot(&Profile::default(), day("2020-12-01"));
        assert_eq!(snap.win_streak, 2);
        assert_eq!(snap.record(), "2-0");
        assert_eq!(snap.methods.wins[WinMethod::KoTko], 2);
        assert_eq!(snap.days_since_last, 183.0);
        assert_eq!(snap.fights_last_365, 2);
        assert!(snap.elo_momentum > 0.0);
    }

    #[test]
    fn activity_window_excludes_old_fights() {
        let mut record = FighterRecord::default();
        record.record_fight(outcome(false, ELO_START, "2018-01-01"));
        record.record_fight(outcome(true, ELO_START, "2019-06-01"));
        let snap = record.snapshot(&Profile::default(), day("2020-01-01"));
        assert_eq!(snap.fights_last_365, 1);
        assert_eq!(snap.win_streak, 1);
        assert_eq!(snap.methods.losses[WinMethod::KoTko], 1);
    }

    #[test]
    fn momentum_looks_back_five_fights() {
        let mut record = FighterRecord::default();
        for month in 1..=7 {
            // An evenly matched win is worth exactly K / 2 = 16 points.
            record.record_fight(outcome(true, record.elo(), &format!("2020-0{month}-01")));
        }
        let snap = record.snapshot(&Profile::default(), day("2021-01-01"));
        assert!((snap.elo_momentum - 5.0 * 16.0).abs() < 1e-9);
    }
}
