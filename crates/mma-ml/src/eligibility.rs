//! Weight-class gating: which matchups the predictor is willing to answer.
//!
//! A matchup is allowed when the two fighters share a ladder and the closest
//! pair of divisions they have actually fought in is at most
//! [`EligibilityRules::max_distance`] steps apart. Both the predictor (as a
//! safety net) and the TUI (to filter the opponent list as you type) call
//! [`EligibilityRules::check`], so the two can never disagree.

use std::collections::BTreeSet;

use crate::division::Division;

/// The gating policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EligibilityRules {
    /// Allowed iff the minimum division distance on a shared ladder is at most
    /// this. With `1`, Welterweight vs Middleweight is allowed but Lightweight
    /// vs Middleweight is refused.
    pub max_distance: u8,
    /// Whether fighters on different ladders (men vs women) may be matched.
    pub allow_cross_gender: bool,
    /// Whether a fighter with no resolvable division (only catch/open weight
    /// bouts) may be matched. Such matchups are flagged low-confidence.
    pub allow_unknown_division: bool,
}

impl EligibilityRules {
    /// The policy the application uses.
    pub const DEFAULT: Self = Self {
        max_distance: 1,
        allow_cross_gender: false,
        allow_unknown_division: true,
    };

    /// Decides whether fighters with these division histories may be matched.
    pub fn check(&self, a: &BTreeSet<Division>, b: &BTreeSet<Division>) -> GateDecision {
        if a.is_empty() || b.is_empty() {
            return if self.allow_unknown_division {
                GateDecision::allowed(None, true)
            } else {
                GateDecision::refused(
                    "weight class unknown for one fighter (matchup not allowed)".into(),
                    None,
                )
            };
        }

        let best = a
            .iter()
            .flat_map(|da| b.iter().filter_map(move |db| da.distance(*db)))
            .min();

        match best {
            Some(distance) if distance <= self.max_distance => {
                GateDecision::allowed(Some(distance), false)
            }
            Some(distance) => GateDecision::refused(
                format!(
                    "too far apart in weight class: closest divisions are {distance} steps \
                     apart on the ladder (need <= {})",
                    self.max_distance
                ),
                Some(distance),
            ),
            None if self.allow_cross_gender => GateDecision::allowed(None, false),
            None => GateDecision::refused(
                format!(
                    "cross-gender matchup not allowed ({} vs {})",
                    genders(a),
                    genders(b)
                ),
                None,
            ),
        }
    }

    /// Shorthand for `check(a, b).allowed`.
    pub fn allows(&self, a: &BTreeSet<Division>, b: &BTreeSet<Division>) -> bool {
        self.check(a, b).allowed
    }
}

impl Default for EligibilityRules {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The outcome of a gate check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateDecision {
    /// Whether the matchup may be predicted.
    pub allowed: bool,
    /// Why it was refused (`None` when allowed).
    pub reason: Option<String>,
    /// Minimum division distance on a shared ladder, when measurable.
    pub distance: Option<u8>,
    /// Allowed, but one side has no known division.
    pub low_confidence: bool,
}

impl GateDecision {
    fn allowed(distance: Option<u8>, low_confidence: bool) -> Self {
        Self {
            allowed: true,
            reason: None,
            distance,
            low_confidence,
        }
    }

    fn refused(reason: String, distance: Option<u8>) -> Self {
        Self {
            allowed: false,
            reason: Some(reason),
            distance,
            low_confidence: false,
        }
    }
}

fn genders(divisions: &BTreeSet<Division>) -> String {
    let unique: BTreeSet<&str> = divisions.iter().map(|d| d.gender.noun()).collect();
    unique.into_iter().collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::division::normalize_weight_class;

    fn divs(raw: &[&str]) -> BTreeSet<Division> {
        raw.iter()
            .filter_map(|s| normalize_weight_class(s))
            .collect()
    }

    const RULES: EligibilityRules = EligibilityRules::DEFAULT;

    #[test]
    fn bantam_feather_vs_heavyweight_is_refused() {
        let gate = RULES.check(
            &divs(&["Bantamweight", "Featherweight"]),
            &divs(&["Heavyweight"]),
        );
        assert!(!gate.allowed);
        assert_eq!(gate.distance, Some(5));
        assert!(gate.reason.unwrap().contains("too far apart"));
    }

    #[test]
    fn adjacent_and_same_divisions_are_allowed() {
        let adjacent = RULES.check(&divs(&["Welterweight"]), &divs(&["Middleweight"]));
        assert!(adjacent.allowed);
        assert_eq!(adjacent.distance, Some(1));
        let same = RULES.check(&divs(&["Lightweight"]), &divs(&["Lightweight Bout"]));
        assert_eq!(same.distance, Some(0));
    }

    #[test]
    fn two_apart_is_refused() {
        assert!(!RULES.allows(&divs(&["Lightweight"]), &divs(&["Middleweight"])));
    }

    #[test]
    fn closest_pair_wins_for_multi_division_fighters() {
        let gate = RULES.check(
            &divs(&["Lightweight", "Welterweight"]),
            &divs(&["Middleweight", "Heavyweight"]),
        );
        assert_eq!((gate.allowed, gate.distance), (true, Some(1)));
    }

    #[test]
    fn cross_gender_is_refused_with_a_readable_reason() {
        let gate = RULES.check(&divs(&["Women's Flyweight"]), &divs(&["Flyweight"]));
        assert!(!gate.allowed);
        assert_eq!(
            gate.reason.as_deref(),
            Some("cross-gender matchup not allowed (women vs men)")
        );
    }

    #[test]
    fn unknown_division_is_allowed_but_low_confidence() {
        let gate = RULES.check(&divs(&["Catch Weight"]), &divs(&["Lightweight"]));
        assert!(gate.allowed && gate.low_confidence);
        assert_eq!(gate.distance, None);
    }

    #[test]
    fn policy_flags_change_the_outcome() {
        let strict = EligibilityRules {
            allow_unknown_division: false,
            ..RULES
        };
        assert!(!strict.allows(&BTreeSet::new(), &divs(&["Lightweight"])));

        let open = EligibilityRules {
            allow_cross_gender: true,
            ..RULES
        };
        assert!(open.allows(&divs(&["Women's Flyweight"]), &divs(&["Heavyweight"])));

        let wide = EligibilityRules {
            max_distance: 2,
            ..RULES
        };
        assert!(wide.allows(&divs(&["Lightweight"]), &divs(&["Middleweight"])));
    }

    #[test]
    fn gate_is_symmetric() {
        let a = divs(&["Featherweight"]);
        let b = divs(&["Welterweight"]);
        assert_eq!(RULES.check(&a, &b), RULES.check(&b, &a));
    }
}
