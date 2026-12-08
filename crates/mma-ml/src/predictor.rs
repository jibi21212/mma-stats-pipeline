//! Serving predictions: a trained model plus live fighter snapshots.

use std::path::Path;

use crate::artifact::ModelArtifact;
use crate::eligibility::EligibilityRules;
use crate::error::Result;
use crate::features::matchup_features;
use crate::history::{Career, FightHistory, Snapshot};
use crate::prediction::{
    Corner, PredictError, Prediction, SnapshotSelector, TaleOfTape, TimelineEntry, Verdict,
};

/// A hypothetical matchup is never a title fight.
const HYPOTHETICAL_TITLE_BOUT: bool = false;

/// A loaded model with the fight history it predicts over.
#[derive(Debug, Clone)]
pub struct Predictor {
    artifact: ModelArtifact,
    history: FightHistory,
    rules: EligibilityRules,
}

/// A fighter snapshot chosen by a [`SnapshotSelector`].
struct Resolved<'a> {
    snapshot: &'a Snapshot,
    label: String,
    low_confidence: bool,
}

impl Predictor {
    /// Loads the model file and rebuilds snapshots from the database.
    pub fn load(model_path: &Path, db_path: &Path) -> Result<Self> {
        let artifact = ModelArtifact::load(model_path)?;
        let history = FightHistory::load(&mma_data::Database::open(db_path)?)?;
        Ok(Self::new(artifact, history))
    }

    /// Pairs a model with a history, using the default weight-class rules.
    pub fn new(artifact: ModelArtifact, history: FightHistory) -> Self {
        Self {
            artifact,
            history,
            rules: EligibilityRules::DEFAULT,
        }
    }

    /// The loaded model.
    pub fn artifact(&self) -> &ModelArtifact {
        &self.artifact
    }

    /// The fight history snapshots come from.
    pub fn history(&self) -> &FightHistory {
        &self.history
    }

    /// The weight-class rules matchups are gated by.
    pub fn rules(&self) -> &EligibilityRules {
        &self.rules
    }

    /// Every fighter with at least one decisive fight, sorted by name.
    pub fn roster(&self) -> impl Iterator<Item = &str> {
        self.history.fighter_names()
    }

    /// A fighter's selectable career points, oldest first.
    pub fn timeline(&self, name: &str) -> Option<Vec<TimelineEntry>> {
        let career = self.history.career(name)?;
        let prime = career.prime.map(|p| p.index);
        Some(
            career
                .entries
                .iter()
                .enumerate()
                .map(|(i, e)| TimelineEntry::new(i, e, Some(i) == prime))
                .collect(),
        )
    }

    /// Predicts "A vs B" for the chosen snapshot of each fighter.
    pub fn predict(
        &self,
        name_a: &str,
        select_a: SnapshotSelector,
        name_b: &str,
        select_b: SnapshotSelector,
    ) -> Result<Prediction, PredictError> {
        let career_a = self.career(name_a)?;
        let career_b = self.career(name_b)?;
        if name_a == name_b {
            return Err(PredictError::SameFighter);
        }
        let a = resolve(name_a, career_a, select_a)?;
        let b = resolve(name_b, career_b, select_b)?;
        let verdict = self.verdict(&a, &b);
        Ok(Prediction {
            a: corner(name_a, &a),
            b: corner(name_b, &b),
            verdict,
            model: self.artifact.classifier.kind(),
            test_accuracy: self.artifact.report.best_scores().accuracy,
        })
    }

    fn career(&self, name: &str) -> Result<&Career, PredictError> {
        self.history
            .career(name)
            .ok_or_else(|| PredictError::UnknownFighter(name.to_string()))
    }

    fn verdict(&self, a: &Resolved<'_>, b: &Resolved<'_>) -> Verdict {
        let (sa, sb) = (a.snapshot, b.snapshot);
        let gate = self.rules.check(&sa.divisions, &sb.divisions);
        if !gate.allowed {
            return Verdict::Refused {
                reason: gate
                    .reason
                    .unwrap_or_else(|| "matchup not allowed".to_string()),
                distance: gate.distance,
            };
        }
        let prob_a = self.artifact.classifier.symmetric_proba(
            &matchup_features(sa, sb, HYPOTHETICAL_TITLE_BOUT),
            &matchup_features(sb, sa, HYPOTHETICAL_TITLE_BOUT),
        );
        let prob_b = 1.0 - prob_a;
        Verdict::Allowed {
            prob_a,
            prob_b,
            low_confidence: gate.low_confidence || a.low_confidence || b.low_confidence,
            distance: gate.distance,
            methods: self
                .artifact
                .method_prior
                .split(&sa.methods, &sb.methods, prob_a, prob_b),
        }
    }
}

fn resolve<'a>(
    name: &str,
    career: &'a Career,
    selector: SnapshotSelector,
) -> Result<Resolved<'a>, PredictError> {
    let historical =
        |entry: &'a crate::history::CareerEntry, label: String, low_confidence| Resolved {
            snapshot: &entry.snapshot,
            label,
            low_confidence,
        };
    match selector {
        SnapshotSelector::Current => Ok(Resolved {
            snapshot: &career.current,
            label: "current".to_string(),
            low_confidence: false,
        }),
        SnapshotSelector::Prime => {
            let (entry, prime) = career
                .prime_entry()
                .ok_or_else(|| PredictError::NoPrime(name.to_string()))?;
            Ok(historical(
                entry,
                format!("prime ({})", entry.date),
                prime.low_confidence,
            ))
        }
        SnapshotSelector::Fight(fight_id) => {
            let entry =
                career
                    .entry_for_fight(fight_id)
                    .ok_or_else(|| PredictError::NoSuchFight {
                        name: name.to_string(),
                        fight_id,
                    })?;
            Ok(historical(
                entry,
                format!("as of {} vs {}", entry.date, entry.opponent),
                false,
            ))
        }
        SnapshotSelector::OnOrBefore(date) => {
            let entry = career.latest_entry_on_or_before(date).ok_or_else(|| {
                PredictError::NotYetFought {
                    name: name.to_string(),
                    date,
                }
            })?;
            Ok(historical(entry, format!("as of {}", entry.date), false))
        }
    }
}

fn corner(name: &str, resolved: &Resolved<'_>) -> Corner {
    Corner {
        name: name.to_string(),
        snapshot_label: resolved.label.clone(),
        tale: TaleOfTape::from_snapshot(resolved.snapshot),
    }
}
