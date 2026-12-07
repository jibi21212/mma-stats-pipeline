//! The supervised training set and its temporal split.

use chrono::NaiveDate;

use crate::features::{FeatureRow, matchup_features};
use crate::history::HistoricalBout;

/// Labelled feature rows.
///
/// Every fight contributes two consecutive rows: winner-as-A (label 1) and
/// loser-as-A (label 0). The mirrored row is the exact negation of the first,
/// so the model cannot learn "whoever is listed first wins".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dataset {
    rows: Vec<FeatureRow>,
    labels: Vec<f64>,
    dates: Vec<NaiveDate>,
}

impl Dataset {
    /// Builds the mirrored training rows for every historical bout.
    pub fn from_bouts(bouts: &[HistoricalBout]) -> Self {
        let mut data = Self::default();
        for hb in bouts {
            let title = hb.bout.title_bout;
            data.push(
                matchup_features(&hb.winner, &hb.loser, title),
                1.0,
                hb.bout.date,
            );
            data.push(
                matchup_features(&hb.loser, &hb.winner, title),
                0.0,
                hb.bout.date,
            );
        }
        data
    }

    fn push(&mut self, row: FeatureRow, label: f64, date: NaiveDate) {
        self.rows.push(row);
        self.labels.push(label);
        self.dates.push(date);
    }

    /// Splits by date: rows before `cutoff` train, rows on or after it test.
    ///
    /// The split is never random: a random split would let the model see the
    /// "future" of fighters whose later fights land in the test set.
    pub fn split_at(&self, cutoff: NaiveDate) -> (Self, Self) {
        let mut train = Self::default();
        let mut test = Self::default();
        for i in 0..self.len() {
            let target = if self.dates[i] < cutoff {
                &mut train
            } else {
                &mut test
            };
            target.push(self.rows[i], self.labels[i], self.dates[i]);
        }
        (train, test)
    }

    /// Feature rows.
    pub fn rows(&self) -> &[FeatureRow] {
        &self.rows
    }

    /// Labels (`1.0` = fighter A won).
    pub fn labels(&self) -> &[f64] {
        &self.labels
    }

    /// Number of rows (twice the number of fights).
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are no rows.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The fight a row belongs to: rows `2k` and `2k + 1` share fight `k`.
    pub fn fight_of_row(row: usize) -> usize {
        row / 2
    }

    /// A new dataset holding only the given rows.
    pub fn subset(&self, rows: &[usize]) -> Self {
        let mut out = Self::default();
        for &i in rows {
            out.push(self.rows[i], self.labels[i], self.dates[i]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::FightHistory;
    use mma_data::fixtures::{FixtureDb, NewFight, NewFighter};

    fn dataset() -> Dataset {
        let db = FixtureDb::new();
        for n in ["A", "B", "C"] {
            db.add_fighter(&NewFighter::named(n));
        }
        db.add_fight(&NewFight::new("2022-06-01", "A", "B"));
        db.add_fight(&NewFight::new("2023-02-01", "C", "A"));
        Dataset::from_bouts(FightHistory::load(&db.open()).unwrap().bouts())
    }

    #[test]
    fn each_fight_yields_a_mirrored_pair() {
        let data = dataset();
        assert_eq!(data.len(), 4);
        assert_eq!(data.labels(), [1.0, 0.0, 1.0, 0.0]);
        assert_eq!(data.rows()[0][0], -data.rows()[1][0]);
        assert_eq!(Dataset::fight_of_row(3), 1);
    }

    #[test]
    fn temporal_split_keeps_pairs_together() {
        let cutoff = crate::date::parse_iso_date("2023-01-01").unwrap();
        let (train, test) = dataset().split_at(cutoff);
        assert_eq!((train.len(), test.len()), (2, 2));
        assert_eq!(test.subset(&[1]).labels(), [0.0]);
    }
}
