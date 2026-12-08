//! Whole-card predictions for the next scheduled event.

use mma_data::{Event, Fight};
use mma_ml::prediction::{Prediction, SnapshotSelector, Verdict};

use super::PredictView;
use crate::app::App;

/// One row in a whole-card prediction run.
#[derive(Debug, Clone)]
pub struct UpcomingFightPrediction {
    pub fight: Fight,
    pub fighter_a: Option<String>,
    pub fighter_b: Option<String>,
    pub result: Option<Prediction>,
    pub error: Option<String>,
}

impl UpcomingFightPrediction {
    /// Whether the model gave odds (not skipped, not refused by the gate).
    pub fn is_predicted(&self) -> bool {
        matches!(
            self.result.as_ref().map(|r| &r.verdict),
            Some(Verdict::Allowed { .. })
        )
    }
}

impl App {
    /// Predict every fight on the next future-dated event in the scraped DB.
    pub(in crate::app) fn predict_latest_upcoming_card(&mut self) {
        self.predict.view = PredictView::UpcomingCard;
        self.predict.card_event = None;
        self.predict.card_predictions.clear();
        self.predict.card_error = None;

        let event = match self.db().and_then(|db| db.next_upcoming_event()) {
            Ok(Some(event)) => event,
            Ok(None) => {
                self.predict.card_error =
                    Some("No upcoming event found in the scraped database.".to_string());
                self.status_line = Some("No upcoming event found.".to_string());
                return;
            }
            Err(e) => {
                self.predict.card_error = Some(format!("Upcoming card lookup failed: {e}"));
                self.status_line = Some(format!("Upcoming card lookup failed: {e}"));
                return;
            }
        };

        let status = self.load_card(event);
        self.status_line = Some(status);
    }

    /// Re-reads the held card's event and fights, which a scrape may have
    /// changed, and predicts them again without changing the view.
    pub(in crate::app) fn reload_held_card(&mut self) {
        let Some(held) = self.predict.card_event.as_ref().map(|e| e.event_id) else {
            return;
        };
        match self.db().and_then(|db| db.events()) {
            Ok(events) => match events.into_iter().find(|e| e.event_id == held) {
                Some(event) => {
                    self.load_card(event);
                }
                None => {
                    self.predict.card_event = None;
                    self.predict.card_predictions.clear();
                    self.predict.card_error =
                        Some("The event is no longer in the scraped database.".to_string());
                }
            },
            Err(e) => {
                self.predict.card_predictions.clear();
                self.predict.card_error = Some(format!("Card load failed: {e}"));
            }
        }
    }

    /// Predicts every fight on `event` and returns the status line describing
    /// the outcome.
    pub(in crate::app) fn load_card(&mut self, event: Event) -> String {
        let event_id = event.event_id;
        let title = event.title.clone();
        self.predict.card_event = Some(event);
        self.predict.card_predictions.clear();
        self.predict.card_error = None;

        let fights = match self.db().and_then(|db| db.fights_for_event(event_id)) {
            Ok(fights) => fights,
            Err(e) => {
                let error = format!("Card load failed: {e}");
                self.predict.card_error = Some(error.clone());
                return error;
            }
        };

        if fights.is_empty() {
            let error = "Upcoming card has no fights recorded.".to_string();
            self.predict.card_error = Some(error.clone());
            return error;
        }

        let rows: Vec<UpcomingFightPrediction> = fights
            .into_iter()
            .map(|fight| self.predict_card_fight(fight))
            .collect();
        let predicted = rows.iter().filter(|row| row.is_predicted()).count();
        let total = rows.len();
        self.predict.card_predictions = rows;
        format!("Predicted {predicted}/{total} fights for {title}.")
    }

    pub(in crate::app) fn predict_card_fight(&self, fight: Fight) -> UpcomingFightPrediction {
        let Some((a, b)) = fight
            .fighter_names()
            .map(|(a, b)| (a.to_string(), b.to_string()))
        else {
            return UpcomingFightPrediction {
                fight,
                fighter_a: None,
                fighter_b: None,
                result: None,
                error: Some("missing fighter names".to_string()),
            };
        };
        let outcome =
            self.predict_pair(&a, SnapshotSelector::Current, &b, SnapshotSelector::Current);
        let (result, error) = match outcome {
            Ok(prediction) => (Some(prediction), None),
            Err(e) => (None, Some(e)),
        };
        UpcomingFightPrediction {
            fight,
            fighter_a: Some(a),
            fighter_b: Some(b),
            result,
            error,
        }
    }
}
