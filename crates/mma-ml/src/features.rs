//! Turning two snapshots into a model input row.
//!
//! Features are **signed differences** (`A - B`) of per-fighter values, plus
//! two symmetric context flags. Swapping A and B negates every difference and
//! leaves the context unchanged, which is what lets training mirror each
//! fight and prediction average both orderings.

use crate::history::Snapshot;

/// Per-fighter values that enter the model as `A - B` differences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffFeature {
    /// Elo going in.
    Elo,
    /// Elo change over the last ~5 fights.
    EloMomentum,
    /// Age in years.
    Age,
    /// Prior fights.
    Experience,
    /// Career win rate.
    WinRate,
    /// Win rate over the last five fights.
    RecentWinRate,
    /// Recent minus career win rate.
    FormDelta,
    /// Days since the previous fight.
    Layoff,
    /// Fights in the previous year.
    Activity,
    /// Reach in inches.
    Reach,
    /// Height in inches.
    Height,
    /// Southpaw flag.
    Southpaw,
    /// Debut flag.
    Debut,
}

impl DiffFeature {
    /// Every difference feature, in model column order.
    pub const ALL: [DiffFeature; 13] = [
        Self::Elo,
        Self::EloMomentum,
        Self::Age,
        Self::Experience,
        Self::WinRate,
        Self::RecentWinRate,
        Self::FormDelta,
        Self::Layoff,
        Self::Activity,
        Self::Reach,
        Self::Height,
        Self::Southpaw,
        Self::Debut,
    ];

    /// The snapshot's value for this feature (`None` when unknown).
    pub fn value(self, s: &Snapshot) -> Option<f64> {
        let flag = |b: bool| if b { 1.0 } else { 0.0 };
        match self {
            Self::Elo => Some(s.elo),
            Self::EloMomentum => Some(s.elo_momentum),
            Self::Age => s.age_years,
            Self::Experience => Some(f64::from(s.n_prior_fights)),
            Self::WinRate => Some(s.winrate_prior),
            Self::RecentWinRate => Some(s.recent_winrate),
            Self::FormDelta => Some(s.form_delta),
            Self::Layoff => Some(s.days_since_last),
            Self::Activity => Some(f64::from(s.fights_last_365)),
            Self::Reach => s.reach_in,
            Self::Height => s.height_in,
            Self::Southpaw => Some(flag(s.southpaw)),
            Self::Debut => Some(flag(s.is_debut())),
        }
    }
}

/// Number of model input columns.
pub const N_FEATURES: usize = DiffFeature::ALL.len() + 2;

/// Column names, in order (stable: they are written into saved models).
pub const FEATURE_NAMES: [&str; N_FEATURES] = [
    "elo_pre_diff",
    "elo_momentum_diff",
    "age_years_diff",
    "n_prior_fights_diff",
    "winrate_prior_diff",
    "recent_winrate_diff",
    "form_delta_diff",
    "days_since_last_diff",
    "fights_last_365_diff",
    "reach_in_diff",
    "height_in_diff",
    "southpaw_diff",
    "is_debut_diff",
    "stance_mismatch",
    "title_bout",
];

/// Column index of the Elo difference (used by the "higher Elo" baseline).
pub const ELO_DIFF: usize = 0;
/// Column index of the experience difference.
pub const EXPERIENCE_DIFF: usize = 3;

/// One model input row. Unknown values are `NaN` until imputed.
pub type FeatureRow = [f64; N_FEATURES];

/// Encodes "A vs B" as a feature row.
pub fn matchup_features(a: &Snapshot, b: &Snapshot, title_bout: bool) -> FeatureRow {
    let mut row = [f64::NAN; N_FEATURES];
    for (slot, feature) in row.iter_mut().zip(DiffFeature::ALL) {
        if let (Some(va), Some(vb)) = (feature.value(a), feature.value(b)) {
            *slot = va - vb;
        }
    }
    let n = DiffFeature::ALL.len();
    row[n] = if a.southpaw == b.southpaw { 0.0 } else { 1.0 };
    row[n + 1] = if title_bout { 1.0 } else { 0.0 };
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{FighterRecord, Profile};
    use chrono::NaiveDate;

    fn snapshot(elo: f64, reach: Option<f64>, southpaw: bool) -> Snapshot {
        let mut s = FighterRecord::default().snapshot(&Profile::default(), NaiveDate::MIN);
        s.elo = elo;
        s.reach_in = reach;
        s.southpaw = southpaw;
        s
    }

    #[test]
    fn names_line_up_with_columns() {
        assert_eq!(FEATURE_NAMES[ELO_DIFF], "elo_pre_diff");
        assert_eq!(FEATURE_NAMES[EXPERIENCE_DIFF], "n_prior_fights_diff");
        assert_eq!(FEATURE_NAMES.len(), N_FEATURES);
    }

    #[test]
    fn swapping_fighters_negates_differences_and_keeps_context() {
        let a = snapshot(1600.0, Some(74.0), true);
        let b = snapshot(1500.0, Some(70.0), false);
        let ab = matchup_features(&a, &b, true);
        let ba = matchup_features(&b, &a, true);
        for i in 0..DiffFeature::ALL.len() {
            let both_unknown = ab[i].is_nan() && ba[i].is_nan();
            assert!(
                both_unknown || ab[i] == -ba[i],
                "{}: {} vs {}",
                FEATURE_NAMES[i],
                ab[i],
                ba[i]
            );
        }
        assert!(ab[2].is_nan(), "age is unknown without a date of birth");
        assert_eq!(ab[ELO_DIFF], 100.0);
        assert_eq!(ab[13..], [1.0, 1.0]);
        assert_eq!(ab[13..], ba[13..]);
    }

    #[test]
    fn unknown_values_become_nan() {
        let row = matchup_features(
            &snapshot(1500.0, None, false),
            &snapshot(1500.0, Some(70.0), false),
            false,
        );
        assert!(row[9].is_nan(), "reach diff");
        assert!(row[2].is_nan(), "age diff (no DOB)");
        assert_eq!(row[13], 0.0);
    }
}
