//! Method of victory: decision, KO/TKO or submission.
//!
//! The win model says *who* wins; this module says *how*. For "A beats B" it
//! blends A's offensive method mix (how A has won) with B's defensive mix (how
//! B has lost), each shrunk towards the league base rate by an
//! empirical-Bayes prior of strength `kappa`, then multiplies by `P(A wins)`.
//! The six joint probabilities across both fighters sum to one.

use std::ops::{Index, IndexMut};

use serde::{Deserialize, Serialize};

/// How a decisive fight ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WinMethod {
    /// Went the distance.
    Decision,
    /// Knockout or technical knockout (including doctor stoppages).
    KoTko,
    /// Submission.
    Submission,
}

impl WinMethod {
    /// All methods, in display order.
    pub const ALL: [WinMethod; 3] = [Self::Decision, Self::KoTko, Self::Submission];

    /// Classifies a raw `fights.method` string.
    ///
    /// Returns `None` for draws, no-contests, overturns, DQs and `"Other"`:
    /// results with no clean finishing method. `"decision"` is tested first;
    /// `"ko"` also catches `"KO/TKO"` and `"TKO - Doctor's Stoppage"`.
    pub fn classify(raw: &str) -> Option<Self> {
        let s = raw.trim().to_lowercase();
        if s.contains("decision") {
            Some(Self::Decision)
        } else if s.contains("ko") {
            Some(Self::KoTko)
        } else if s.contains("sub") {
            Some(Self::Submission)
        } else {
            None
        }
    }

    /// Short label for display, e.g. `"KO/TKO"`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Decision => "decision",
            Self::KoTko => "KO/TKO",
            Self::Submission => "submission",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Decision => 0,
            Self::KoTko => 1,
            Self::Submission => 2,
        }
    }
}

/// How many fights a fighter has won (or lost) by each method.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodCounts([u32; 3]);

impl MethodCounts {
    /// Records one more fight ending by `method`.
    pub fn record(&mut self, method: WinMethod) {
        self[method] += 1;
    }

    /// Total fights counted.
    pub fn total(&self) -> u32 {
        self.0.iter().sum()
    }
}

impl Index<WinMethod> for MethodCounts {
    type Output = u32;
    fn index(&self, method: WinMethod) -> &u32 {
        &self.0[method.index()]
    }
}

impl IndexMut<WinMethod> for MethodCounts {
    fn index_mut(&mut self, method: WinMethod) -> &mut u32 {
        &mut self.0[method.index()]
    }
}

/// A probability for each [`WinMethod`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MethodProbabilities {
    /// Probability of a decision.
    pub decision: f64,
    /// Probability of a KO/TKO.
    pub ko_tko: f64,
    /// Probability of a submission.
    pub submission: f64,
}

impl MethodProbabilities {
    /// The uniform distribution.
    pub const UNIFORM: Self = Self::splat(1.0 / 3.0);

    const fn splat(p: f64) -> Self {
        Self {
            decision: p,
            ko_tko: p,
            submission: p,
        }
    }

    fn from_fn(mut f: impl FnMut(WinMethod) -> f64) -> Self {
        Self {
            decision: f(WinMethod::Decision),
            ko_tko: f(WinMethod::KoTko),
            submission: f(WinMethod::Submission),
        }
    }

    /// The probability assigned to `method`.
    pub fn get(&self, method: WinMethod) -> f64 {
        match method {
            WinMethod::Decision => self.decision,
            WinMethod::KoTko => self.ko_tko,
            WinMethod::Submission => self.submission,
        }
    }

    /// Sum of the three probabilities.
    pub fn total(&self) -> f64 {
        self.decision + self.ko_tko + self.submission
    }

    /// Every probability multiplied by `factor`.
    pub fn scaled(&self, factor: f64) -> Self {
        Self::from_fn(|m| self.get(m) * factor)
    }

    /// `(method, probability)` pairs in display order.
    pub fn iter(&self) -> impl Iterator<Item = (WinMethod, f64)> + '_ {
        WinMethod::ALL.into_iter().map(|m| (m, self.get(m)))
    }

    /// The most likely method.
    pub fn most_likely(&self) -> WinMethod {
        self.iter()
            .max_by(|x, y| x.1.total_cmp(&y.1))
            .map_or(WinMethod::Decision, |(m, _)| m)
    }
}

/// The league-wide method prior used to shrink individual fighters' records.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MethodPrior {
    /// League base rate of each method (all entries strictly positive).
    pub base_rate: MethodProbabilities,
    /// Shrinkage strength: how many fights of league-average belief are
    /// blended in before a fighter's own record dominates.
    pub kappa: f64,
}

impl MethodPrior {
    /// The shrinkage strength used by the application.
    pub const DEFAULT_KAPPA: f64 = 6.0;

    /// Estimates the base rate from the methods of decisive fights.
    ///
    /// Each class is floored away from zero (then renormalised) so that the
    /// tilt in [`Self::conditional`] can never divide by zero. With no data
    /// the base rate is uniform.
    pub fn estimate(methods: impl IntoIterator<Item = WinMethod>, kappa: f64) -> Self {
        const FLOOR: f64 = 1e-3;
        let mut counts = MethodCounts::default();
        methods.into_iter().for_each(|m| counts.record(m));
        let total = f64::from(counts.total());
        let base_rate = if total == 0.0 {
            MethodProbabilities::UNIFORM
        } else {
            let raw = MethodProbabilities::from_fn(|m| f64::from(counts[m]) / total + FLOOR);
            raw.scaled(1.0 / raw.total())
        };
        Self { base_rate, kappa }
    }

    /// `P(method | the attacker wins)`.
    ///
    /// Both the attacker's offensive mix and the defender's defensive mix are
    /// shrunk towards the base rate, multiplied, divided by the base rate and
    /// renormalised. With no personal data the result is exactly the base rate.
    pub fn conditional(&self, offense: MethodCounts, defense: MethodCounts) -> MethodProbabilities {
        let shrink = |counts: MethodCounts, m: WinMethod| {
            (f64::from(counts[m]) + self.kappa * self.base_rate.get(m))
                / (f64::from(counts.total()) + self.kappa)
        };
        let tilt = MethodProbabilities::from_fn(|m| {
            shrink(offense, m) * shrink(defense, m) / self.base_rate.get(m)
        });
        let total = tilt.total();
        if total > 0.0 {
            tilt.scaled(1.0 / total)
        } else {
            self.base_rate
        }
    }

    /// The joint method distribution for a matchup with win probabilities
    /// `prob_a` / `prob_b`.
    pub fn split(
        &self,
        a: &MethodRecord,
        b: &MethodRecord,
        prob_a: f64,
        prob_b: f64,
    ) -> MethodSplit {
        let a_given_win = self.conditional(a.wins, b.losses);
        let b_given_win = self.conditional(b.wins, a.losses);
        MethodSplit {
            a: a_given_win.scaled(prob_a),
            b: b_given_win.scaled(prob_b),
            a_given_win,
            b_given_win,
            kappa: self.kappa,
        }
    }
}

/// A fighter's prior wins and losses broken down by method.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodRecord {
    /// How the fighter has won.
    pub wins: MethodCounts,
    /// How the fighter has lost.
    pub losses: MethodCounts,
}

/// The joint win-method distribution for a matchup.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MethodSplit {
    /// `P(A wins by method)`; sums to `P(A wins)`.
    pub a: MethodProbabilities,
    /// `P(B wins by method)`; sums to `P(B wins)`.
    pub b: MethodProbabilities,
    /// `P(method | A wins)`; sums to one.
    pub a_given_win: MethodProbabilities,
    /// `P(method | B wins)`; sums to one.
    pub b_given_win: MethodProbabilities,
    /// The shrinkage strength used.
    pub kappa: f64,
}

/// One held-out fight for grading the method model: the winner's offensive
/// record, the loser's defensive record and the actual method.
#[derive(Debug, Clone, Copy)]
pub struct MethodSample {
    /// The winner's wins by method before this fight.
    pub winner_wins: MethodCounts,
    /// The loser's losses by method before this fight.
    pub loser_losses: MethodCounts,
    /// How the fight actually ended.
    pub actual: WinMethod,
}

/// Held-out multiclass log-loss of the method model against the base rate.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MethodGrade {
    /// Number of graded fights.
    pub n_test: usize,
    /// Mean log-loss of [`MethodPrior::conditional`].
    pub log_loss: Option<f64>,
    /// Mean log-loss of always predicting the base rate.
    pub baseline_log_loss: Option<f64>,
}

impl MethodPrior {
    /// Grades the conditional model on held-out samples.
    pub fn grade(&self, samples: &[MethodSample]) -> MethodGrade {
        const EPS: f64 = 1e-12;
        if samples.is_empty() {
            return MethodGrade {
                n_test: 0,
                log_loss: None,
                baseline_log_loss: None,
            };
        }
        let (model, baseline) = samples.iter().fold((0.0, 0.0), |(model, base), s| {
            let q = self
                .conditional(s.winner_wins, s.loser_losses)
                .get(s.actual);
            let b = self.base_rate.get(s.actual);
            (model - q.max(EPS).ln(), base - b.max(EPS).ln())
        });
        let n = samples.len() as f64;
        MethodGrade {
            n_test: samples.len(),
            log_loss: Some(model / n),
            baseline_log_loss: Some(baseline / n),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(decision: u32, ko: u32, sub: u32) -> MethodCounts {
        MethodCounts([decision, ko, sub])
    }

    fn assert_close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-12, "{a} != {b}");
    }

    #[test]
    fn classifies_raw_method_strings() {
        let cases = [
            ("Decision - Unanimous", Some(WinMethod::Decision)),
            ("Decision - Split", Some(WinMethod::Decision)),
            ("KO/TKO", Some(WinMethod::KoTko)),
            ("TKO - Doctor's Stoppage", Some(WinMethod::KoTko)),
            ("Submission", Some(WinMethod::Submission)),
            ("DQ", None),
            ("Overturned", None),
            ("Other", None),
            ("", None),
        ];
        for (raw, expected) in cases {
            assert_eq!(WinMethod::classify(raw), expected, "{raw}");
        }
    }

    #[test]
    fn base_rate_is_floored_and_normalised() {
        let prior = MethodPrior::estimate([WinMethod::Decision, WinMethod::Decision], 6.0);
        assert_close(prior.base_rate.total(), 1.0);
        assert!(prior.base_rate.submission > 0.0);
        assert!(prior.base_rate.decision > 0.99);
        assert_eq!(
            MethodPrior::estimate([], 6.0).base_rate,
            MethodProbabilities::UNIFORM
        );
    }

    #[test]
    fn debut_fighters_get_exactly_the_base_rate() {
        let prior = MethodPrior::estimate(
            [
                WinMethod::Decision,
                WinMethod::KoTko,
                WinMethod::KoTko,
                WinMethod::Submission,
            ],
            6.0,
        );
        let q = prior.conditional(MethodCounts::default(), MethodCounts::default());
        for m in WinMethod::ALL {
            assert_close(q.get(m), prior.base_rate.get(m));
        }
    }

    #[test]
    fn knockout_artists_tilt_towards_ko() {
        let prior = MethodPrior::estimate(WinMethod::ALL, 6.0);
        let q = prior.conditional(counts(0, 10, 0), counts(0, 5, 0));
        assert_eq!(q.most_likely(), WinMethod::KoTko);
        assert_close(q.total(), 1.0);
    }

    #[test]
    fn split_is_coherent() {
        let prior = MethodPrior::estimate(WinMethod::ALL, 6.0);
        let a = MethodRecord {
            wins: counts(3, 4, 1),
            losses: counts(1, 0, 1),
        };
        let b = MethodRecord {
            wins: counts(5, 0, 0),
            losses: counts(0, 2, 2),
        };
        let split = prior.split(&a, &b, 0.7, 0.3);
        assert_close(split.a.total() + split.b.total(), 1.0);
        assert_close(split.a.total(), 0.7);
        assert_close(split.a_given_win.total(), 1.0);
        assert_close(split.b_given_win.total(), 1.0);
    }

    #[test]
    fn grading_reports_both_losses() {
        let prior = MethodPrior::estimate(WinMethod::ALL, 6.0);
        let grade = prior.grade(&[MethodSample {
            winner_wins: counts(0, 3, 0),
            loser_losses: counts(0, 2, 0),
            actual: WinMethod::KoTko,
        }]);
        assert_eq!(grade.n_test, 1);
        assert!(grade.log_loss.unwrap() < grade.baseline_log_loss.unwrap());
        assert_eq!(prior.grade(&[]).log_loss, None);
    }
}
