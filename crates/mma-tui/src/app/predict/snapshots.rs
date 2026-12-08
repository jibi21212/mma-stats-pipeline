//! The snapshot picker: choose which version of each fighter to predict.

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use mma_ml::prediction::SnapshotSelector;

use super::PredictSlot;
use crate::app::App;

impl App {
    /// Keys while the snapshot-picker overlay is open. Rows are
    /// `[Current, Prime, <fight 0>, <fight 1>, ...]`; Up/Down navigate, Left/Right
    /// switch which fighter is being picked, Enter commits the snapshot + re-runs.
    /// Esc and Ctrl+S close the picker (handled in `interpret_key`).
    pub(in crate::app) fn on_key_snapshot_picker(&mut self, key: KeyEvent) -> Result<()> {
        let total = 2 + self.predict.picker_snaps.len(); // Current + Prime + fights
        match key.code {
            KeyCode::Up => {
                self.predict.picker_selected = self.predict.picker_selected.saturating_sub(1);
            }
            KeyCode::Down => {
                if self.predict.picker_selected + 1 < total {
                    self.predict.picker_selected += 1;
                }
            }
            KeyCode::Left | KeyCode::Right => {
                let other = self.predict.picker_slot.other();
                let name = match other {
                    PredictSlot::A => self.predict.name_a.clone(),
                    PredictSlot::B => self.predict.name_b.clone(),
                };
                if let Some(name) = name {
                    self.open_snapshot_picker_for(other, &name);
                }
            }
            KeyCode::Enter => {
                let sel = self.snapshot_selector_for_index(self.predict.picker_selected);
                match self.predict.picker_slot {
                    PredictSlot::A => self.predict.snap_a = sel,
                    PredictSlot::B => self.predict.snap_b = sel,
                }
                self.predict.picker_open = false;
                self.maybe_run_prediction();
            }
            _ => {}
        }
        Ok(())
    }

    /// Toggle prime-vs-prime: if A is already on its prime, reset BOTH sides to
    /// current; otherwise set BOTH to prime. Re-runs the prediction.
    pub(in crate::app) fn toggle_prime_vs_prime(&mut self) {
        if self.predict.snap_a == SnapshotSelector::Prime {
            self.predict.snap_a = SnapshotSelector::Current;
            self.predict.snap_b = SnapshotSelector::Current;
            self.status_line = Some("Snapshots reset to current.".to_string());
        } else {
            self.predict.snap_a = SnapshotSelector::Prime;
            self.predict.snap_b = SnapshotSelector::Prime;
            self.status_line = Some("Prime vs prime.".to_string());
        }
        self.maybe_run_prediction();
    }

    /// Open the snapshot picker for `slot`, loading that fighter's timeline.
    pub(in crate::app) fn open_snapshot_picker(&mut self, slot: PredictSlot) {
        let name = match slot {
            PredictSlot::A => self.predict.name_a.clone(),
            PredictSlot::B => self.predict.name_b.clone(),
        };
        if let Some(name) = name {
            self.open_snapshot_picker_for(slot, &name);
        }
    }

    pub(in crate::app) fn open_snapshot_picker_for(&mut self, slot: PredictSlot, name: &str) {
        let timeline = self
            .engine
            .predictor()
            .and_then(|predictor| predictor.timeline(name));
        match timeline {
            Some(snaps) => {
                self.predict.picker_open = true;
                self.predict.picker_slot = slot;
                self.predict.picker_snaps = snaps;
                self.predict.picker_selected = 0;
            }
            None => {
                self.predict.picker_open = false;
                self.status_line = Some(format!("No career timeline for {name}."));
            }
        }
    }

    /// Map a picker row index to a snapshot selector: 0 = Current, 1 = Prime,
    /// 2.. = the corresponding fight.
    pub(in crate::app) fn snapshot_selector_for_index(&self, idx: usize) -> SnapshotSelector {
        match idx {
            0 => SnapshotSelector::Current,
            1 => SnapshotSelector::Prime,
            i => self
                .predict
                .picker_snaps
                .get(i - 2)
                .map_or(SnapshotSelector::Current, |s| {
                    SnapshotSelector::Fight(s.fight_id)
                }),
        }
    }
}
