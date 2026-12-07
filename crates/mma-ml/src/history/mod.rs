//! The chronological career walk.
//!
//! Every decisive fight is replayed in date order. For each one, both
//! fighters' [`Snapshot`]s are taken **before** the result is applied, so a
//! snapshot only ever reflects strictly earlier fights. Those pre-fight
//! snapshots feed three consumers:
//!
//! * the training set (one example per fight),
//! * each fighter's [`Career`] timeline (for "as of fight X" and "prime"
//!   predictions), and
//! * the held-out grading of the method-of-victory model.

mod bout;
mod career;
mod profile;
mod record;
mod snapshot;

use std::collections::{BTreeMap, HashMap};

use chrono::NaiveDate;
use mma_data::{Database, Fight, Fighter};

pub use bout::{Bout, labelled_bouts};
pub use career::{Career, CareerEntry, Prime, pick_prime};
pub use profile::Profile;
pub use record::{
    DEBUT_LAYOFF_DAYS, ELO_K, ELO_START, FightOutcome, FighterRecord, expected_score,
};
pub use snapshot::Snapshot;

/// A decisive fight together with both fighters' pre-fight snapshots.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoricalBout {
    /// The fight.
    pub bout: Bout,
    /// The winner's state going in.
    pub winner: Snapshot,
    /// The loser's state going in.
    pub loser: Snapshot,
}

/// The result of replaying every decisive fight in the database.
#[derive(Debug, Clone, Default)]
pub struct FightHistory {
    bouts: Vec<HistoricalBout>,
    careers: BTreeMap<String, Career>,
    as_of: Option<NaiveDate>,
}

impl FightHistory {
    /// Loads fighters and fights from the database and replays them.
    pub fn load(db: &Database) -> mma_data::Result<Self> {
        Ok(Self::build(&db.fighters()?, &db.fights()?))
    }

    /// Replays `fights` in chronological order.
    pub fn build(fighters: &[Fighter], fights: &[Fight]) -> Self {
        let profiles: HashMap<&str, Profile> = fighters
            .iter()
            .map(|f| (f.name.as_str(), Profile::from_fighter(f)))
            .collect();
        let no_profile = Profile::default();
        let profile_of = |name: &str| profiles.get(name).unwrap_or(&no_profile);

        let mut walk = Walk::default();
        for bout in labelled_bouts(fights) {
            walk.replay(bout, &profile_of);
        }
        walk.finish(&profile_of)
    }

    /// Every decisive fight with its pre-fight snapshots, oldest first.
    pub fn bouts(&self) -> &[HistoricalBout] {
        &self.bouts
    }

    /// The date "current" snapshots are taken at: the latest decisive fight.
    pub fn as_of(&self) -> Option<NaiveDate> {
        self.as_of
    }

    /// A fighter's career, if they have at least one decisive fight.
    pub fn career(&self, name: &str) -> Option<&Career> {
        self.careers.get(name)
    }

    /// Names of every fighter with a career, sorted.
    pub fn fighter_names(&self) -> impl Iterator<Item = &str> {
        self.careers.keys().map(String::as_str)
    }

    /// `(name, career)` pairs, sorted by name.
    pub fn careers(&self) -> impl Iterator<Item = (&str, &Career)> {
        self.careers
            .iter()
            .map(|(name, career)| (name.as_str(), career))
    }
}

/// Mutable state of an in-progress walk.
#[derive(Default)]
struct Walk {
    records: HashMap<String, FighterRecord>,
    entries: HashMap<String, Vec<CareerEntry>>,
    bouts: Vec<HistoricalBout>,
}

impl Walk {
    fn replay<'p>(&mut self, bout: Bout, profile_of: &impl Fn(&str) -> &'p Profile) {
        let winner = self
            .record(&bout.winner)
            .snapshot(profile_of(&bout.winner), bout.date);
        let loser = self
            .record(&bout.loser)
            .snapshot(profile_of(&bout.loser), bout.date);

        self.push_entry(&bout, &bout.winner, &bout.loser, true, &winner);
        self.push_entry(&bout, &bout.loser, &bout.winner, false, &loser);

        let (winner_elo, loser_elo) = (winner.elo, loser.elo);
        let outcome = |won, opponent_elo| FightOutcome {
            won,
            opponent_elo,
            date: bout.date,
            division: bout.division,
            method: bout.method,
        };
        self.record(&bout.winner)
            .record_fight(outcome(true, loser_elo));
        self.record(&bout.loser)
            .record_fight(outcome(false, winner_elo));

        self.bouts.push(HistoricalBout {
            bout,
            winner,
            loser,
        });
    }

    fn record(&mut self, name: &str) -> &mut FighterRecord {
        self.records.entry(name.to_string()).or_default()
    }

    fn push_entry(
        &mut self,
        bout: &Bout,
        fighter: &str,
        opponent: &str,
        won: bool,
        snapshot: &Snapshot,
    ) {
        self.entries
            .entry(fighter.to_string())
            .or_default()
            .push(CareerEntry {
                fight_id: bout.fight_id,
                date: bout.date,
                opponent: opponent.to_string(),
                won,
                weight_class: bout.weight_class.clone(),
                snapshot: snapshot.clone(),
            });
    }

    fn finish<'p>(mut self, profile_of: &impl Fn(&str) -> &'p Profile) -> FightHistory {
        let as_of = self.bouts.last().map(|b| b.bout.date);
        let careers = match as_of {
            None => BTreeMap::new(),
            Some(now) => self
                .records
                .iter()
                .map(|(name, record)| {
                    let entries = self.entries.remove(name).unwrap_or_default();
                    let career = Career {
                        prime: pick_prime(&entries),
                        current: record.snapshot(profile_of(name), now),
                        entries,
                    };
                    (name.clone(), career)
                })
                .collect(),
        };
        FightHistory {
            bouts: self.bouts,
            careers,
            as_of,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mma_data::fixtures::{FixtureDb, NewFight, NewFighter};

    fn history() -> FightHistory {
        let db = FixtureDb::new();
        for name in ["A", "B", "C"] {
            db.add_fighter(&NewFighter {
                date_of_birth: Some("1990-01-01".into()),
                ..NewFighter::named(name)
            });
        }
        db.add_fight(&NewFight::new("2020-01-01", "A", "B").method("KO/TKO"));
        db.add_fight(&NewFight::new("2020-06-01", "A", "C").weight_class("Welterweight Bout"));
        db.add_fight(&NewFight::new("2020-09-01", "B", "C").method("Draw"));
        db.add_fight(&NewFight::new("2021-01-01", "C", "B").method("Submission"));
        FightHistory::load(&db.open()).unwrap()
    }

    #[test]
    fn first_fight_sees_baseline_state_only() {
        let h = history();
        let first = &h.bouts()[0];
        assert_eq!(first.winner.elo, ELO_START);
        assert_eq!(first.loser.elo, ELO_START);
        assert!(first.winner.is_debut() && first.loser.is_debut());
    }

    #[test]
    fn second_fight_sees_only_the_first() {
        let h = history();
        let second = &h.bouts()[1];
        assert_eq!(second.winner.n_prior_fights, 1);
        assert_eq!(second.winner.record(), "1-0");
        assert_eq!(second.winner.days_since_last, 152.0);
        assert!(second.winner.elo > ELO_START);
        assert!(second.loser.is_debut());
    }

    #[test]
    fn draws_are_skipped_and_careers_are_complete() {
        let h = history();
        assert_eq!(h.bouts().len(), 3);
        assert_eq!(h.fighter_names().collect::<Vec<_>>(), ["A", "B", "C"]);
        assert_eq!(h.as_of(), crate::date::parse_iso_date("2021-01-01"));

        let a = h.career("A").unwrap();
        assert_eq!(a.entries.len(), 2);
        assert_eq!(a.current.record(), "2-0");
        assert_eq!(a.divisions().len(), 2, "lightweight + welterweight");
        assert_eq!(a.current.methods.wins[crate::method::WinMethod::KoTko], 1);
    }

    #[test]
    fn method_counters_are_leakage_safe() {
        let h = history();
        let last = &h.bouts()[2];
        assert_eq!(last.bout.method, Some(crate::method::WinMethod::Submission));
        assert_eq!(last.winner.methods.wins.total(), 0, "C had not won before");
        assert_eq!(
            last.loser.methods.losses.total(),
            1,
            "B lost once by KO before"
        );
    }

    #[test]
    fn same_day_tournament_replays_the_semifinal_first() {
        let db = FixtureDb::new();
        let final_id = db.add_fight(&NewFight::new("1994-03-11", "A", "C"));
        let semi_id = db.add_fight(&NewFight::new("1994-03-11", "A", "B"));
        let h = FightHistory::load(&db.open()).unwrap();

        let a = h.career("A").unwrap();
        let semi = a.entry_for_fight(semi_id).unwrap();
        let last = a.entry_for_fight(final_id).unwrap();
        assert_eq!(semi.snapshot.record(), "0-0");
        assert_eq!(last.snapshot.record(), "1-0");
        assert_eq!(
            a.latest_entry_on_or_before(semi.date).unwrap().fight_id,
            final_id
        );
    }

    #[test]
    fn a_fight_without_a_method_contributes_nothing() {
        let db = FixtureDb::new();
        db.add_fight(&NewFight::new("2020-01-01", "A", "B"));
        db.add_fight(&NewFight::new("2030-01-01", "A", "B").method(""));
        db.add_fight(&NewFight {
            method: None,
            ..NewFight::new("2030-02-01", "C", "A")
        });
        let h = FightHistory::load(&db.open()).unwrap();

        assert_eq!(h.bouts().len(), 1);
        assert_eq!(h.as_of(), crate::date::parse_iso_date("2020-01-01"));
        assert_eq!(h.career("A").unwrap().current.record(), "1-0");
        assert!(h.career("C").is_none());
    }

    #[test]
    fn career_lookups() {
        let h = history();
        let b = h.career("B").unwrap();
        let fight_id = b.entries[1].fight_id;
        assert_eq!(b.entry_for_fight(fight_id).unwrap().opponent, "C");
        let day = crate::date::parse_iso_date("2020-12-31").unwrap();
        assert_eq!(
            b.latest_entry_on_or_before(day).unwrap().fight_id,
            b.entries[0].fight_id
        );
        assert!(b.prime_entry().is_some());
    }
}
