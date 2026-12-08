//! The Predict screen's pure state: slots, candidates, snapshots and views.

use mma_data::Event;
use mma_ml::prediction::{Prediction, SnapshotSelector, TimelineEntry};

use super::UpcomingFightPrediction;

/// Which of the two predict slots currently has focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PredictSlot {
    #[default]
    A,
    B,
}

/// Which result surface the Predict screen is currently showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PredictView {
    #[default]
    Manual,
    UpcomingCard,
}

/// State for the Predict screen.
#[derive(Debug, Clone, Default)]
pub struct PredictState {
    /// Which output surface is active.
    pub view: PredictView,
    /// Slot currently being edited / picked.
    pub slot: PredictSlot,
    /// Selected weight-class filter, as an index into
    /// `eligibility.weight_classes`. `None` = "All weight classes" (no filter).
    /// When `Some(i)`, the candidate POOL for BOTH slots is restricted to
    /// fighters who fought in `weight_classes[i]` (composing with the
    /// eligibility rules on slot B).
    pub weight_class: Option<usize>,
    /// Chosen fighter A (None until picked).
    pub name_a: Option<String>,
    /// Chosen fighter B (None until picked).
    pub name_b: Option<String>,
    /// Active fuzzy query for the focused slot.
    pub query: String,
    /// The unfiltered candidate POOL for the focused slot: the full roster when
    /// the OTHER slot is empty, or the OTHER slot's eligible opponents when it
    /// holds a pick. The fuzzy query ranks over THIS pool only, so an ineligible
    /// opponent can never be selected.
    pub pool: Vec<String>,
    /// Candidate names for the focused slot (fuzzy-filtered `pool`).
    pub candidates: Vec<String>,
    /// Index of the highlighted candidate.
    pub selected: usize,
    /// Last prediction result, if any.
    pub result: Option<Prediction>,
    /// Last error message (e.g. model not trained / unknown fighter).
    pub error: Option<String>,
    /// Which career snapshot of fighter A to use.
    pub snap_a: SnapshotSelector,
    /// Which career snapshot of fighter B to use.
    pub snap_b: SnapshotSelector,
    /// Whether the snapshot picker overlay is open (drill into a career timeline).
    pub picker_open: bool,
    /// Which slot the picker is choosing a snapshot for.
    pub picker_slot: PredictSlot,
    /// The picker's fighter timeline (the two anchors Current/Prime are prepended
    /// by the renderer; these are the per-fight rows).
    pub picker_snaps: Vec<TimelineEntry>,
    /// Highlighted picker row: 0 = Current, 1 = Prime, 2.. = `picker_snaps[i-2]`.
    pub picker_selected: usize,
    /// Event selected by the whole-card predictor.
    pub card_event: Option<Event>,
    /// Per-fight prediction rows for `card_event`.
    pub card_predictions: Vec<UpcomingFightPrediction>,
    /// Whole-card loading/query error, such as no upcoming event in the DB.
    pub card_error: Option<String>,
}

impl PredictSlot {
    pub fn other(self) -> PredictSlot {
        match self {
            PredictSlot::A => PredictSlot::B,
            PredictSlot::B => PredictSlot::A,
        }
    }
}

impl PredictState {
    pub fn toggle_slot(&mut self) {
        self.slot = self.slot.other();
        self.query.clear();
        self.selected = 0;
    }

    pub fn select_prev(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn select_next(&mut self) {
        if self.selected + 1 < self.candidates.len() {
            self.selected += 1;
        }
    }

    pub fn clamp_selection(&mut self) {
        if self.candidates.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.candidates.len() {
            self.selected = self.candidates.len() - 1;
        }
    }

    pub fn highlighted_candidate(&self) -> Option<&str> {
        self.candidates.get(self.selected).map(String::as_str)
    }

    pub fn commit_slot(&mut self, name: String) {
        // A new fighter resets that slot's snapshot to current (a prime/fight_id
        // from a previous fighter is meaningless for this one).
        match self.slot {
            PredictSlot::A => {
                self.name_a = Some(name);
                self.snap_a = SnapshotSelector::Current;
            }
            PredictSlot::B => {
                self.name_b = Some(name);
                self.snap_b = SnapshotSelector::Current;
            }
        }
        self.query.clear();
        self.selected = 0;
    }

    /// The committed name (if any) in the slot OPPOSITE the focused one. This is
    /// the fighter that constrains the focused slot's eligible pool (the gate is
    /// symmetric, so the OTHER slot's eligible set lists the fighters allowed here).
    pub fn other_committed(&self) -> Option<&str> {
        match self.slot {
            PredictSlot::A => self.name_b.as_deref(),
            PredictSlot::B => self.name_a.as_deref(),
        }
    }

    /// The committed name (if any) in the FOCUSED slot.
    pub fn focused_committed(&self) -> Option<&str> {
        match self.slot {
            PredictSlot::A => self.name_a.as_deref(),
            PredictSlot::B => self.name_b.as_deref(),
        }
    }

    /// Replace the focused slot's candidate `pool`. If the focused slot already
    /// holds a pick that is NOT in the new pool (the OTHER slot's choice made it
    /// ineligible), clear that pick and return the dropped name so the caller can
    /// surface a notice. This is the pure core of the "never let an ineligible
    /// pairing persist" rule.
    pub fn set_pool(&mut self, pool: Vec<String>) -> Option<String> {
        self.pool = pool;

        let stale = match self.focused_committed() {
            Some(name) if !self.pool.iter().any(|n| n == name) => Some(name.to_string()),
            _ => None,
        };
        if stale.is_some() {
            match self.slot {
                PredictSlot::A => {
                    self.name_a = None;
                    self.snap_a = SnapshotSelector::Current;
                }
                PredictSlot::B => {
                    self.name_b = None;
                    self.snap_b = SnapshotSelector::Current;
                }
            }
            // The slot reverts to picking, so reset the query/highlight.
            self.query.clear();
            self.selected = 0;
            // A cleared pick also invalidates any stale prediction/error.
            self.result = None;
            self.error = None;
        }
        stale
    }

    pub fn advance_after_commit(&mut self) {
        if self.slot == PredictSlot::A && self.name_b.is_none() {
            self.slot = PredictSlot::B;
            self.query.clear();
            self.selected = 0;
        }
    }

    /// Cycle the weight-class selection by `dir` (+1 forward / -1 back) over the
    /// sequence `[All, class_0, class_1, ..., class_{n-1}]` (so `n + 1` options),
    /// where `n` is the number of fetched classes. `None` is "All weight classes".
    /// PURE: mutates only the index and resets the live query/highlight (the focused
    /// slot reverts to fresh picking under the new filter); the caller re-filters the
    /// pools + clears any out-of-class picks. With no classes fetched this is a no-op
    /// (only "All" exists).
    pub fn cycle_weight_class(&mut self, dir: i32, n_classes: usize) {
        if n_classes == 0 {
            self.weight_class = None;
            return;
        }
        let total = n_classes as i64 + 1; // +1 for the "All" sentinel
        // Map current selection to a position: 0 = All, i+1 = class i.
        let cur = match self.weight_class {
            None => 0i64,
            Some(i) => i as i64 + 1,
        };
        let next = (cur + dir as i64).rem_euclid(total);
        self.weight_class = if next == 0 {
            None
        } else {
            Some((next - 1) as usize)
        };
        self.query.clear();
        self.selected = 0;
    }

    pub fn both_selected(&self) -> bool {
        self.name_a.is_some() && self.name_b.is_some()
    }

    /// Wipe both fighter slots, snapshots, the last result, and the upcoming-card
    /// view, then return focus to slot A with an empty query.
    pub fn clear_matchup(&mut self) {
        self.name_a = None;
        self.name_b = None;
        self.snap_a = SnapshotSelector::Current;
        self.snap_b = SnapshotSelector::Current;
        self.result = None;
        self.error = None;
        self.query.clear();
        self.selected = 0;
        self.slot = PredictSlot::A;
        self.view = PredictView::Manual;
        self.card_event = None;
        self.card_predictions.clear();
        self.card_error = None;
        self.picker_open = false;
        self.picker_snaps.clear();
        self.picker_selected = 0;
    }
}

#[cfg(test)]
mod tests {
    use mma_ml::prediction::Verdict;

    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn predict_toggle_and_commit_flow() {
        let mut p = PredictState::default();
        assert_eq!(p.slot, PredictSlot::A);
        p.candidates = names(&["Jon Jones", "Jan Blachowicz"]);
        p.selected = 1;
        assert_eq!(p.highlighted_candidate(), Some("Jan Blachowicz"));

        p.commit_slot("Jan Blachowicz".to_string());
        assert_eq!(p.name_a.as_deref(), Some("Jan Blachowicz"));
        p.advance_after_commit();
        assert_eq!(p.slot, PredictSlot::B);

        p.candidates = names(&["Jon Jones"]);
        p.selected = 0;
        p.commit_slot("Jon Jones".to_string());
        assert!(p.both_selected());
    }

    #[test]
    fn predict_other_and_focused_committed_track_the_slot() {
        let mut p = PredictState {
            name_a: Some("Alex".into()),
            name_b: Some("Bob".into()),
            ..Default::default()
        };
        // Focused on A: focused = A, other = B.
        p.slot = PredictSlot::A;
        assert_eq!(p.focused_committed(), Some("Alex"));
        assert_eq!(p.other_committed(), Some("Bob"));
        // Focused on B: focused = B, other = A.
        p.slot = PredictSlot::B;
        assert_eq!(p.focused_committed(), Some("Bob"));
        assert_eq!(p.other_committed(), Some("Alex"));
    }

    #[test]
    fn set_pool_keeps_an_eligible_focused_pick() {
        // Focused slot B holds "Bob", which is still in the new (eligible) pool:
        // nothing is dropped.
        let mut p = PredictState {
            slot: PredictSlot::B,
            name_a: Some("Alex".into()),
            name_b: Some("Bob".into()),
            ..Default::default()
        };
        let dropped = p.set_pool(names(&["Bob", "Cara"]));
        assert_eq!(dropped, None);
        assert_eq!(p.name_b.as_deref(), Some("Bob"));
        assert_eq!(p.pool, names(&["Bob", "Cara"]));
    }

    #[test]
    fn set_pool_clears_a_now_ineligible_focused_pick() {
        // Focused slot B holds "Bob", but the new pool (eligible vs the OTHER
        // slot's pick) no longer contains him -> clear B and report the drop.
        let mut p = PredictState {
            slot: PredictSlot::B,
            name_a: Some("Alex".into()),
            name_b: Some("Bob".into()),
            query: "bo".into(),
            selected: 3,
            result: None,
            error: Some("stale".into()),
            ..Default::default()
        };
        let dropped = p.set_pool(names(&["Cara", "Dana"]));
        assert_eq!(dropped.as_deref(), Some("Bob"));
        assert_eq!(p.name_b, None);
        // Slot reverts to picking: query/highlight reset, stale prediction cleared.
        assert_eq!(p.query, "");
        assert_eq!(p.selected, 0);
        assert_eq!(p.error, None);
        // The OTHER slot is untouched.
        assert_eq!(p.name_a.as_deref(), Some("Alex"));
    }

    #[test]
    fn set_pool_leaves_an_empty_focused_slot_alone() {
        // No committed pick in the focused slot -> nothing to drop; pool just set.
        let mut p = PredictState {
            slot: PredictSlot::A,
            name_b: Some("Bob".into()),
            ..Default::default()
        };
        let dropped = p.set_pool(names(&["X", "Y", "Z"]));
        assert_eq!(dropped, None);
        assert_eq!(p.name_a, None);
        assert_eq!(p.pool, names(&["X", "Y", "Z"]));
    }

    #[test]
    fn cycle_weight_class_walks_all_then_each_class_and_wraps() {
        let mut p = PredictState::default();
        let n = 2; // [All, class0, class1]

        // Start at All (None).
        assert_eq!(p.weight_class, None);
        // Forward: None -> class0 -> class1 -> None ...
        p.cycle_weight_class(1, n);
        assert_eq!(p.weight_class, Some(0));
        p.cycle_weight_class(1, n);
        assert_eq!(p.weight_class, Some(1));
        p.cycle_weight_class(1, n);
        assert_eq!(p.weight_class, None);

        // Backward from All wraps to the LAST class.
        p.cycle_weight_class(-1, n);
        assert_eq!(p.weight_class, Some(1));
        p.cycle_weight_class(-1, n);
        assert_eq!(p.weight_class, Some(0));
        p.cycle_weight_class(-1, n);
        assert_eq!(p.weight_class, None);
    }

    #[test]
    fn cycle_weight_class_is_noop_without_fetched_classes() {
        let mut p = PredictState {
            weight_class: None,
            query: "search".into(),
            selected: 2,
            ..Default::default()
        };
        p.cycle_weight_class(1, 0);
        assert_eq!(p.weight_class, None);
    }

    #[test]
    fn cycle_weight_class_resets_query_and_highlight() {
        let mut p = PredictState {
            query: "ades".into(),
            selected: 3,
            ..Default::default()
        };
        p.cycle_weight_class(1, 2);
        assert_eq!(p.weight_class, Some(0));
        assert_eq!(p.query, "");
        assert_eq!(p.selected, 0);
    }

    fn sample_prediction() -> Prediction {
        use mma_ml::method::{MethodProbabilities, MethodSplit};
        use mma_ml::model::ModelKind;
        use mma_ml::prediction::{Corner, TaleOfTape};
        let tale = TaleOfTape {
            elo: 1500.0,
            age: None,
            record: "0-0".into(),
            reach_in: None,
            height_in: None,
            stance: None,
            recent_winrate: 0.0,
            form_delta: 0.0,
            layoff_days: 0.0,
            divisions: Vec::new(),
        };
        let corner = |name: &str| Corner {
            name: name.into(),
            snapshot_label: "current".into(),
            tale: tale.clone(),
        };
        let even = MethodProbabilities {
            decision: 0.5,
            ko_tko: 0.3,
            submission: 0.2,
        };
        Prediction {
            a: corner("Alex"),
            b: corner("Bob"),
            verdict: Verdict::Allowed {
                prob_a: 0.62,
                prob_b: 0.38,
                low_confidence: false,
                distance: Some(0),
                methods: MethodSplit {
                    a: even,
                    b: even,
                    a_given_win: even,
                    b_given_win: even,
                    kappa: 6.0,
                },
            },
            model: ModelKind::Logistic,
            test_accuracy: 0.6,
        }
    }

    #[test]
    fn clear_matchup_wipes_picks_snaps_result_and_card() {
        let mut p = PredictState {
            view: PredictView::UpcomingCard,
            slot: PredictSlot::B,
            name_a: Some("Alex".into()),
            name_b: Some("Bob".into()),
            snap_a: SnapshotSelector::Prime,
            snap_b: SnapshotSelector::Fight(9),
            query: "bo".into(),
            selected: 2,
            result: Some(sample_prediction()),
            error: Some("stale".into()),
            picker_open: true,
            card_event: Some(Event {
                event_id: 1,
                title: "UFC 1".into(),
                date: None,
                location: None,
            }),
            card_error: Some("nope".into()),
            ..Default::default()
        };
        p.clear_matchup();
        assert_eq!(p.name_a, None);
        assert_eq!(p.name_b, None);
        assert_eq!(p.snap_a, SnapshotSelector::Current);
        assert_eq!(p.snap_b, SnapshotSelector::Current);
        assert_eq!(p.result, None);
        assert_eq!(p.error, None);
        assert_eq!(p.query, "");
        assert_eq!(p.selected, 0);
        assert_eq!(p.slot, PredictSlot::A);
        assert_eq!(p.view, PredictView::Manual);
        assert!(p.card_event.is_none());
        assert!(p.card_predictions.is_empty());
        assert_eq!(p.card_error, None);
        assert!(!p.picker_open);
    }
}
