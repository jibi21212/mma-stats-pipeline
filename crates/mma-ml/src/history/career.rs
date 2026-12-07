//! A fighter's career: one pre-fight snapshot per bout, plus their "prime".

use std::collections::BTreeSet;

use chrono::NaiveDate;

use crate::division::Division;
use crate::history::snapshot::Snapshot;

/// Ignore a fighter's first few fights when picking a prime.
const PRIME_MIN_FIGHTS: u32 = 3;
/// Width of the centred rolling mean applied to Elo before picking a prime.
const PRIME_SMOOTH_WINDOW: usize = 3;
/// Weight on career-relative smoothed Elo in the prime score.
const PRIME_WEIGHT_ELO: f64 = 0.6;
/// Weight on the active win streak in the prime score.
const PRIME_WEIGHT_STREAK: f64 = 0.4;
/// A streak this long maxes out the streak component.
const PRIME_STREAK_CAP: u32 = 5;

/// One fight in a fighter's career, with their state going into it.
#[derive(Debug, Clone, PartialEq)]
pub struct CareerEntry {
    /// The fight's primary key.
    pub fight_id: i64,
    /// When it happened.
    pub date: NaiveDate,
    /// Who they fought.
    pub opponent: String,
    /// Whether they won.
    pub won: bool,
    /// The raw weight-class string, for display.
    pub weight_class: Option<String>,
    /// Their state before the fight.
    pub snapshot: Snapshot,
}

/// Where in a career the fighter peaked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prime {
    /// Index into [`Career::entries`].
    pub index: usize,
    /// Set when the career was too short to apply the minimum-fights gate.
    pub low_confidence: bool,
}

/// A fighter's full recorded career.
#[derive(Debug, Clone, PartialEq)]
pub struct Career {
    /// Pre-fight snapshots, oldest first.
    pub entries: Vec<CareerEntry>,
    /// Their state now (as of the latest fight date in the database).
    pub current: Snapshot,
    /// Their peak, when they have at least one fight.
    pub prime: Option<Prime>,
}

impl Career {
    /// Every division fought in, across the whole career.
    pub fn divisions(&self) -> &BTreeSet<Division> {
        &self.current.divisions
    }

    /// The entry for a specific fight.
    pub fn entry_for_fight(&self, fight_id: i64) -> Option<&CareerEntry> {
        self.entries.iter().find(|e| e.fight_id == fight_id)
    }

    /// The most recent entry on or before `day`.
    pub fn latest_entry_on_or_before(&self, day: NaiveDate) -> Option<&CareerEntry> {
        self.entries.iter().take_while(|e| e.date <= day).last()
    }

    /// The prime entry, if any.
    pub fn prime_entry(&self) -> Option<(&CareerEntry, Prime)> {
        let prime = self.prime?;
        self.entries.get(prime.index).map(|entry| (entry, prime))
    }
}

/// Picks the prime: the qualifying entry maximising
/// `0.6 * elo_norm + 0.4 * streak_norm`.
///
/// * Entries qualify once the fighter has [`PRIME_MIN_FIGHTS`] prior fights.
///   If none qualify, every entry does and the result is low-confidence.
/// * `elo_norm` rescales a centred rolling mean of pre-fight Elo to the
///   fighter's own `[min, max]` over qualifying entries (their peak, not the
///   league's); smoothing stops one upset from reading as a prime.
/// * `streak_norm = min(streak, 5) / 5`.
/// * Ties go to the earliest entry.
pub fn pick_prime(entries: &[CareerEntry]) -> Option<Prime> {
    if entries.is_empty() {
        return None;
    }
    let smoothed = centred_rolling_mean(
        &entries.iter().map(|e| e.snapshot.elo).collect::<Vec<_>>(),
        PRIME_SMOOTH_WINDOW,
    );

    let gated: Vec<usize> = (0..entries.len())
        .filter(|&i| entries[i].snapshot.n_prior_fights >= PRIME_MIN_FIGHTS)
        .collect();
    let low_confidence = gated.is_empty();
    let candidates = if low_confidence {
        (0..entries.len()).collect()
    } else {
        gated
    };

    let (lo, hi) = candidates
        .iter()
        .map(|&i| smoothed[i])
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        });
    let span = hi - lo;

    let score = |i: usize| {
        let elo_norm = if span == 0.0 {
            1.0
        } else {
            (smoothed[i] - lo) / span
        };
        let streak = entries[i].snapshot.win_streak.min(PRIME_STREAK_CAP);
        let streak_norm = f64::from(streak) / f64::from(PRIME_STREAK_CAP);
        PRIME_WEIGHT_ELO * elo_norm + PRIME_WEIGHT_STREAK * streak_norm
    };

    let mut best = candidates[0];
    let mut best_score = score(best);
    for &i in &candidates[1..] {
        let s = score(i);
        if s > best_score {
            best = i;
            best_score = s;
        }
    }
    Some(Prime {
        index: best,
        low_confidence,
    })
}

/// Mean of each value with its `window / 2` neighbours on each side, the
/// window shrinking at the edges.
fn centred_rolling_mean(values: &[f64], window: usize) -> Vec<f64> {
    let half = window / 2;
    (0..values.len())
        .map(|i| {
            let slice = &values[i.saturating_sub(half)..(i + half + 1).min(values.len())];
            slice.iter().sum::<f64>() / slice.len() as f64
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::profile::Profile;
    use crate::history::record::FighterRecord;

    fn entry(elo: f64, n_prior: u32, streak: u32) -> CareerEntry {
        let mut snapshot = FighterRecord::default().snapshot(&Profile::default(), NaiveDate::MIN);
        snapshot.elo = elo;
        snapshot.n_prior_fights = n_prior;
        snapshot.win_streak = streak;
        CareerEntry {
            fight_id: i64::from(n_prior),
            date: NaiveDate::MIN,
            opponent: String::new(),
            won: true,
            weight_class: None,
            snapshot,
        }
    }

    #[test]
    fn rolling_mean_shrinks_at_the_edges() {
        assert_eq!(
            centred_rolling_mean(&[1.0, 2.0, 3.0, 4.0], 3),
            [1.5, 2.0, 3.0, 3.5]
        );
    }

    #[test]
    fn smoothing_beats_a_single_spike() {
        // A one-fight spike at index 4 is outweighed by a sustained run.
        let elos = [
            1500.0, 1510.0, 1520.0, 1600.0, 1700.0, 1450.0, 1640.0, 1650.0, 1660.0,
        ];
        let entries: Vec<_> = elos
            .iter()
            .enumerate()
            .map(|(i, &e)| entry(e, i as u32, 0))
            .collect();
        let prime = pick_prime(&entries).unwrap();
        assert!(!prime.low_confidence);
        assert!(prime.index >= 6, "picked {}", prime.index);
    }

    #[test]
    fn short_careers_are_low_confidence() {
        let prime = pick_prime(&[entry(1500.0, 0, 0), entry(1516.0, 1, 1)]).unwrap();
        assert!(prime.low_confidence);
        assert!(pick_prime(&[]).is_none());
    }

    #[test]
    fn ties_go_to_the_earliest_entry() {
        let entries = [
            entry(1500.0, 3, 2),
            entry(1500.0, 4, 2),
            entry(1500.0, 5, 2),
        ];
        assert_eq!(pick_prime(&entries).unwrap().index, 0);
    }
}
