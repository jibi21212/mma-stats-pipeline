//! Matchup gating and weight-class membership for the Predict screen.

use std::collections::{BTreeSet, HashMap};

use mma_ml::division::{Division, WeightClass};
use mma_ml::eligibility::EligibilityRules;
use mma_ml::predictor::Predictor;

/// Which matchups are allowed and which weight classes each fighter has
/// fought in, captured from the predictor when it loads. All gating on the
/// Predict screen is applied against this cache using the same
/// [`EligibilityRules`] the predictor enforces, so the two never disagree.
#[derive(Debug, Clone, Default)]
pub struct EligibilityState {
    /// The policy the predictor enforces.
    pub rules: EligibilityRules,
    /// `fighter name -> the divisions they have fought in`.
    pub divisions: HashMap<String, BTreeSet<Division>>,
    /// The weight classes at least one roster fighter has fought in, men's
    /// ladder first, lightest first. The Predict screen's class picker.
    pub weight_classes: Vec<WeightClass>,
}

impl EligibilityState {
    /// Captures the policy and every fighter's divisions from `predictor`.
    pub fn from_predictor(predictor: &Predictor) -> Self {
        let divisions: HashMap<String, BTreeSet<Division>> = predictor
            .history()
            .careers()
            .map(|(name, career)| (name.to_string(), career.divisions().clone()))
            .collect();
        Self::new(*predictor.rules(), divisions)
    }

    /// The state for an explicit policy and division map.
    pub fn new(rules: EligibilityRules, divisions: HashMap<String, BTreeSet<Division>>) -> Self {
        let weight_classes = WeightClass::ALL
            .into_iter()
            .filter(|wc| divisions.values().any(|d| d.contains(&wc.division)))
            .collect();
        Self {
            rules,
            divisions,
            weight_classes,
        }
    }

    fn divisions_of(&self, name: &str) -> BTreeSet<Division> {
        self.divisions.get(name).cloned().unwrap_or_default()
    }

    /// Sorted opponent names for `a` that the policy ALLOWS, excluding `a`.
    pub fn eligible_opponents(&self, a: &str, roster: &[String]) -> Vec<String> {
        let divs_a = self.divisions_of(a);
        let mut out: Vec<String> = roster
            .iter()
            .filter(|n| n.as_str() != a)
            .filter(|n| self.rules.allows(&divs_a, &self.divisions_of(n)))
            .cloned()
            .collect();
        out.sort();
        out
    }

    /// Where `class` sits in `weight_classes`, if it is still listed.
    pub fn class_index(&self, class: Option<WeightClass>) -> Option<usize> {
        let division = class?.division;
        self.weight_classes
            .iter()
            .position(|wc| wc.division == division)
    }

    /// Whether fighter `name` has fought in weight class `wc`.
    pub fn fighter_in_class(&self, name: &str, wc: &WeightClass) -> bool {
        self.divisions
            .get(name)
            .is_some_and(|d| d.contains(&wc.division))
    }

    /// The subset of `roster` whose fighters fought in `wc`, in roster order.
    pub fn in_class(&self, wc: &WeightClass, roster: &[String]) -> Vec<String> {
        roster
            .iter()
            .filter(|n| self.fighter_in_class(n, wc))
            .cloned()
            .collect()
    }

    /// COMPOSE the eligibility gate with the weight-class filter into one
    /// candidate pool: `eligible_opponents(other)` when `other` is `Some`
    /// (the symmetric gate, excludes `other`), else the full `roster`; then
    /// narrowed to `class` when `Some`.
    pub fn compose_pool(
        &self,
        other: Option<&str>,
        class: Option<&WeightClass>,
        roster: &[String],
    ) -> Vec<String> {
        let base = match other {
            Some(name) => self.eligible_opponents(name, roster),
            None => roster.to_vec(),
        };
        match class {
            Some(wc) => base
                .into_iter()
                .filter(|n| self.fighter_in_class(n, wc))
                .collect(),
            None => base,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn class(name: &str) -> WeightClass {
        *WeightClass::ALL
            .iter()
            .find(|wc| wc.name == name)
            .expect("a ladder weight class")
    }

    fn fought_in(classes: &[&str]) -> BTreeSet<Division> {
        classes.iter().map(|name| class(name).division).collect()
    }

    /// Pereira at Heavyweight, Adesanya + Whittaker at Middleweight, under the
    /// default policy (max distance 1): two populated weight classes.
    fn stub_eligibility() -> EligibilityState {
        let divisions = HashMap::from([
            ("Alex Pereira".to_string(), fought_in(&["Heavyweight"])),
            ("Israel Adesanya".to_string(), fought_in(&["Middleweight"])),
            ("Robert Whittaker".to_string(), fought_in(&["Middleweight"])),
        ]);
        let elig = EligibilityState::new(EligibilityRules::DEFAULT, divisions);
        assert_eq!(
            elig.weight_classes,
            [class("Middleweight"), class("Heavyweight")],
            "only populated classes, lightest first"
        );
        elig
    }

    #[test]
    fn a_selected_class_keeps_its_identity_when_the_list_changes() {
        let selected = Some(class("Middleweight"));
        let grown = EligibilityState::new(
            EligibilityRules::DEFAULT,
            HashMap::from([(
                "A".to_string(),
                fought_in(&["Welterweight", "Middleweight", "Heavyweight"]),
            )]),
        );
        assert_eq!(grown.class_index(selected), Some(1));

        let gone = EligibilityState::new(
            EligibilityRules::DEFAULT,
            HashMap::from([("A".to_string(), fought_in(&["Heavyweight"]))]),
        );
        assert_eq!(gone.class_index(selected), None);
    }

    #[test]
    fn in_class_filters_roster_by_membership() {
        let elig = stub_eligibility();
        let roster = names(&["Alex Pereira", "Israel Adesanya", "Robert Whittaker"]);

        // Middleweight (M#6) -> Adesanya + Whittaker (NOT Pereira).
        let mw = class("Middleweight");
        assert_eq!(
            elig.in_class(&mw, &roster),
            names(&["Israel Adesanya", "Robert Whittaker"])
        );
        // Heavyweight (M#8) -> only Pereira.
        let hw = class("Heavyweight");
        assert_eq!(elig.in_class(&hw, &roster), names(&["Alex Pereira"]));
    }

    #[test]
    fn compose_pool_all_classes_is_pure_eligibility() {
        let elig = stub_eligibility();
        let roster = names(&["Alex Pereira", "Israel Adesanya", "Robert Whittaker"]);

        // No class filter, no other slot -> the whole roster (current behaviour).
        assert_eq!(elig.compose_pool(None, None, &roster), roster);

        // No class filter, slot A = Adesanya -> eligible opponents only:
        // Whittaker (M#6, dist 0) stays; Pereira (M#8, dist 2 > 1) is gated out.
        assert_eq!(
            elig.compose_pool(Some("Israel Adesanya"), None, &roster),
            names(&["Robert Whittaker"])
        );
    }

    #[test]
    fn compose_pool_narrows_slot_a_by_selected_class() {
        let elig = stub_eligibility();
        let roster = names(&["Alex Pereira", "Israel Adesanya", "Robert Whittaker"]);

        // Slot A pool (no other slot) restricted to Middleweight: Pereira dropped.
        let mw = class("Middleweight");
        assert_eq!(
            elig.compose_pool(None, Some(&mw), &roster),
            names(&["Israel Adesanya", "Robert Whittaker"])
        );
        // Restricted to Heavyweight: only Pereira.
        let hw = class("Heavyweight");
        assert_eq!(
            elig.compose_pool(None, Some(&hw), &roster),
            names(&["Alex Pereira"])
        );
    }

    #[test]
    fn compose_pool_composes_class_filter_with_eligibility_on_slot_b() {
        let elig = stub_eligibility();
        let roster = names(&["Alex Pereira", "Israel Adesanya", "Robert Whittaker"]);
        let mw = class("Middleweight");
        let hw = class("Heavyweight");

        // Slot A = Adesanya, class = Middleweight: pool is eligible-vs-Adesanya
        // (Whittaker) AND in Middleweight (Whittaker) -> [Whittaker].
        assert_eq!(
            elig.compose_pool(Some("Israel Adesanya"), Some(&mw), &roster),
            names(&["Robert Whittaker"])
        );

        // Slot A = Adesanya, class = Heavyweight: the only Heavyweight is Pereira,
        // but Pereira is INELIGIBLE vs Adesanya -> pool is EMPTY (compose, not OR).
        assert_eq!(
            elig.compose_pool(Some("Israel Adesanya"), Some(&hw), &roster),
            Vec::<String>::new()
        );
    }
}
