//! The Predict screen: two fighter slots with eligibility-filtered
//! candidates, career snapshots ([`snapshots`]), and whole-card predictions
//! ([`card`]). [`state`] holds the screen's pure state.

mod card;
mod snapshots;
mod state;

pub use card::UpcomingFightPrediction;
pub use state::{PredictSlot, PredictState, PredictView};

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use mma_ml::division::WeightClass;
use mma_ml::prediction::{Prediction, SnapshotSelector};

use super::App;
use super::keys::typing_char;
use crate::fuzzy;

impl App {
    /// Reset both Predict slots and return to an empty manual search.
    pub(super) fn clear_matchup(&mut self) {
        self.radar = None;
        self.predict.clear_matchup();
        self.refresh_predict_pool();
        self.recompute_predict_candidates();
    }

    pub(super) fn on_key_predict(&mut self, key: KeyEvent) -> Result<()> {
        if self.radar.is_some() {
            return Ok(());
        }
        // The snapshot picker overlay grabs all keys while open.
        if self.predict.picker_open {
            return self.on_key_snapshot_picker(key);
        }
        match key.code {
            KeyCode::Tab => {
                self.predict.view = PredictView::Manual;
                self.cycle_weight_class(1);
            }
            KeyCode::BackTab => {
                self.predict.view = PredictView::Manual;
                self.cycle_weight_class(-1);
            }
            KeyCode::Left | KeyCode::Right => {
                self.predict.view = PredictView::Manual;
                self.predict.toggle_slot();
                // The focused slot changed, so its pool now depends on the OTHER
                // slot's pick; refresh it before re-ranking.
                self.refresh_predict_pool();
                self.recompute_predict_candidates();
            }
            KeyCode::Up => self.predict.select_prev(),
            KeyCode::Down => self.predict.select_next(),
            KeyCode::Enter => {
                self.predict.view = PredictView::Manual;
                if let Some(name) = self.predict.highlighted_candidate() {
                    let name = name.to_string();
                    self.predict.commit_slot(name.clone());
                    // The just-committed pick constrains the OTHER slot. If that
                    // slot holds a pick the new gate no longer allows, clear it so
                    // a stale ineligible pairing can never persist (re-pick case).
                    self.validate_other_slot(&name);
                    self.predict.advance_after_commit();
                    // Recompute the (now focused) slot's eligible pool + ranking.
                    self.refresh_predict_pool();
                    self.recompute_predict_candidates();
                    self.maybe_run_prediction();
                }
            }
            KeyCode::Backspace => {
                self.predict.view = PredictView::Manual;
                self.predict.query.pop();
                self.recompute_predict_candidates();
            }
            _ => {
                if let Some(c) = typing_char(key) {
                    self.predict.view = PredictView::Manual;
                    self.predict.query.push(c);
                    self.recompute_predict_candidates();
                }
            }
        }
        Ok(())
    }

    /// After committing `just_committed` in the focused slot, check the OTHER
    /// slot: if it holds a pick that is no longer in the composed candidate pool,
    /// clear it.
    ///
    /// Covers the re-pick case — both slots filled, then the user changes one to a
    /// fighter that makes the existing opponent ineligible. The composed pool is
    /// symmetric (the gate is symmetric and the class filter is the same for both
    /// slots), so the other slot is valid iff it appears in
    /// `predict_pool_for(just_committed)` (eligible vs `just_committed` AND in the
    /// selected class).
    pub(super) fn validate_other_slot(&mut self, just_committed: &str) {
        let other = match self.predict.slot.other() {
            PredictSlot::A => self.predict.name_a.clone(),
            PredictSlot::B => self.predict.name_b.clone(),
        };
        let Some(other_name) = other else { return };

        let pool = self.predict_pool_for(Some(just_committed));

        if !pool.iter().any(|n| n == &other_name) {
            match self.predict.slot.other() {
                PredictSlot::A => {
                    self.predict.name_a = None;
                    self.predict.snap_a = SnapshotSelector::Current;
                }
                PredictSlot::B => {
                    self.predict.name_b = None;
                    self.predict.snap_b = SnapshotSelector::Current;
                }
            }
            self.predict.result = None;
            self.predict.error = None;
            self.status_line = Some(format!(
                "{other_name} is no longer in the candidate pool — pick cleared."
            ));
        }
    }

    /// Recompute the FOCUSED slot's candidate pool and clear any now-ineligible
    /// pick in the FOCUSED slot.
    ///
    /// The pool COMPOSES two filters:
    ///   1. the OTHER slot's eligible opponents (computed LOCALLY from the
    ///      startup-fetched eligibility policy + divisions) when that slot holds a
    ///      pick, else the full roster — the symmetric eligibility gate, and
    ///   2. the selected WEIGHT-CLASS filter (fighters who fought in the chosen
    ///      class), or no class filter when "All weight classes" is selected.
    ///
    /// So `pool = in-class AND eligible(other, b, rules)`. If the focused slot
    /// itself already holds a pick that is no longer in the pool (the other slot's
    /// choice OR a new class selection dropped it), that pick is cleared so an
    /// ineligible / out-of-class matchup can never persist.
    pub(super) fn refresh_predict_pool(&mut self) {
        if self.engine.predictor().is_none() {
            self.predict.pool.clear();
            return;
        }
        // The name committed in the slot OPPOSITE the one currently focused; it
        // constrains the focused slot's eligible opponents.
        let other = self.predict.other_committed().map(str::to_string);
        let pool = self.predict_pool_for(other.as_deref());

        let dropped = self.predict.set_pool(pool);
        if let Some(name) = dropped {
            self.status_line = Some(format!(
                "{name} is no longer in the candidate pool — pick cleared."
            ));
        }
    }

    /// PURE: the candidate pool for a slot whose OPPOSITE slot holds `other` (or
    /// `None` when empty), composing the eligibility gate with the selected
    /// weight-class filter. Used by [`Self::refresh_predict_pool`] and unit-tested
    /// directly. The base pool is `eligible_opponents(other)` when `other` is set
    /// (symmetric gate), else the full roster; it is THEN narrowed to the selected
    /// class (no-op for "All"). NOTHING about the ladder is hardcoded — the class
    /// is looked up by index in the fetched `weight_classes`.
    pub fn predict_pool_for(&self, other: Option<&str>) -> Vec<String> {
        self.eligibility
            .compose_pool(other, self.selected_weight_class(), &self.roster)
    }

    /// The currently-selected [`WeightClass`], or `None` for "All weight classes"
    /// (or when the cached index no longer maps to a class). Resolved by index into
    /// the fetched ladder, so the selection survives only as long as that ladder.
    pub fn selected_weight_class(&self) -> Option<&WeightClass> {
        self.predict
            .weight_class
            .and_then(|i| self.eligibility.weight_classes.get(i))
    }

    /// Change the weight-class filter by `dir` (+1 forward / -1 back) over
    /// `[All, ...fetched classes]`, then re-apply the filter: drop any committed
    /// pick (in EITHER slot) that is no longer in the newly-selected class, and
    /// recompute the focused slot's pool + ranked candidates. The class filter is
    /// the SAME for both slots, so a class change can invalidate either pick.
    pub(super) fn cycle_weight_class(&mut self, dir: i32) {
        let n = self.eligibility.weight_classes.len();
        self.predict.cycle_weight_class(dir, n);

        // Drop any committed pick that falls out of the newly-selected class. The
        // class filter applies to BOTH slots independently of the eligibility gate.
        if let Some(wc) = self.selected_weight_class().cloned() {
            if let Some(a) = self.predict.name_a.clone()
                && !self.eligibility.fighter_in_class(&a, &wc)
            {
                self.predict.name_a = None;
                self.predict.result = None;
                self.predict.error = None;
            }
            if let Some(b) = self.predict.name_b.clone()
                && !self.eligibility.fighter_in_class(&b, &wc)
            {
                self.predict.name_b = None;
                self.predict.result = None;
                self.predict.error = None;
            }
        }

        let label = match self.selected_weight_class() {
            Some(wc) => wc.name.to_string(),
            None => "All weight classes".to_string(),
        };
        self.status_line = Some(format!("Weight class: {label}."));

        self.refresh_predict_pool();
        self.recompute_predict_candidates();
    }

    pub(super) fn recompute_predict_candidates(&mut self) {
        self.predict.candidates = fuzzy::rank(&self.predict.pool, &self.predict.query);
        self.predict.clamp_selection();
    }

    /// Predicts `a` vs `b` with the given snapshots, or explains why not.
    pub(super) fn predict_pair(
        &self,
        a: &str,
        select_a: SnapshotSelector,
        b: &str,
        select_b: SnapshotSelector,
    ) -> Result<Prediction, String> {
        let predictor = self.engine.require()?;
        predictor
            .predict(a, select_a, b, select_b)
            .map_err(|e| e.to_string())
    }

    pub(super) fn maybe_run_prediction(&mut self) {
        self.predict.view = PredictView::Manual;
        if let Some(status) = self.run_manual_prediction() {
            self.status_line = Some(status);
        }
    }

    /// Predicts the picked matchup, if both slots are filled, without changing
    /// the view. Returns the status line describing the outcome.
    pub(super) fn run_manual_prediction(&mut self) -> Option<String> {
        let (Some(a), Some(b)) = (self.predict.name_a.clone(), self.predict.name_b.clone()) else {
            return None;
        };
        match self.predict_pair(&a, self.predict.snap_a, &b, self.predict.snap_b) {
            Ok(result) => {
                self.predict.result = Some(result);
                self.predict.error = None;
                Some(format!("Predicted {a} vs {b}."))
            }
            Err(e) => {
                self.predict.result = None;
                let status = format!("Prediction failed: {e}");
                self.predict.error = Some(e);
                Some(status)
            }
        }
    }
}
