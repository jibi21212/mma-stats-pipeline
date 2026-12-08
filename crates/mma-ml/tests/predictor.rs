//! End-to-end: a synthetic league in a real SQLite file is trained on,
//! persisted, reloaded and queried through the public API.

use std::sync::OnceLock;

use chrono::{Duration, NaiveDate, Utc};
use mma_data::fixtures::{FixtureDb, NewFight, NewFighter};
use mma_ml::MlError;
use mma_ml::artifact::{FORMAT_VERSION, ModelArtifact};
use mma_ml::history::FightHistory;
use mma_ml::method::WinMethod;
use mma_ml::prediction::{PredictError, SnapshotSelector, Verdict};
use mma_ml::predictor::Predictor;
use mma_ml::training::{TrainingConfig, train};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

/// A group of fighters who only fight each other.
struct Group {
    prefix: &'static str,
    size: usize,
    weight_class: &'static str,
}

const GROUPS: [Group; 3] = [
    Group {
        prefix: "Light",
        size: 24,
        weight_class: "Lightweight Bout",
    },
    Group {
        prefix: "Heavy",
        size: 6,
        weight_class: "Heavyweight Bout",
    },
    Group {
        prefix: "Straw",
        size: 8,
        weight_class: "Women's Strawweight Bout",
    },
];

fn name(prefix: &str, skill: usize) -> String {
    format!("{prefix} Fighter {skill:02}")
}

/// Fights from 2018 to 2024 where the more skilled fighter (higher index)
/// usually wins, so Elo carries real signal across the 2023 cutoff.
fn league_db(first: NaiveDate, days: i64) -> FixtureDb {
    let db = FixtureDb::new();
    let mut rng = ChaCha8Rng::seed_from_u64(7);
    for group in &GROUPS {
        for skill in 0..group.size {
            db.add_fighter(&NewFighter {
                date_of_birth: Some(format!("{}-06-15", 1985 + skill % 10)),
                reach_in: Some(68 + (skill % 7) as i64),
                height_in: Some(66 + (skill % 6) as i64),
                stance: Some(
                    if skill % 4 == 0 {
                        "Southpaw"
                    } else {
                        "Orthodox"
                    }
                    .into(),
                ),
                ..NewFighter::named(&name(group.prefix, skill))
            });
        }
    }
    let methods = ["Decision - Unanimous", "KO/TKO", "Submission"];
    for day in (0..days).step_by(3) {
        let date = (first + Duration::days(day)).format("%Y-%m-%d").to_string();
        let group = &GROUPS[rng.random_range(0..GROUPS.len())];
        let a = rng.random_range(0..group.size);
        let b = (a + rng.random_range(1..group.size)) % group.size;
        let p_a = 1.0 / (1.0 + (-(a as f64 - b as f64) * 0.35).exp());
        let (winner, loser) = if rng.random_bool(p_a) { (a, b) } else { (b, a) };
        // Strong fighters finish fights; weaker ones go the distance.
        let method = methods[(winner + rng.random_range(0..2)) % 3];
        db.add_fight(
            &NewFight::new(
                &date,
                &name(group.prefix, winner),
                &name(group.prefix, loser),
            )
            .weight_class(group.weight_class)
            .method(method),
        );
    }
    db
}

fn day(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

/// The league history and a predictor trained on it, built once.
fn predictor() -> &'static Predictor {
    static PREDICTOR: OnceLock<Predictor> = OnceLock::new();
    PREDICTOR.get_or_init(|| {
        let db = league_db(day("2018-01-01"), 7 * 365);
        let history = FightHistory::load(&db.open()).unwrap();
        let model = train(&history, &TrainingConfig::default(), |_| {}).unwrap();
        Predictor::new(ModelArtifact::new(model, Utc::now()), history)
    })
}

const STRONG: &str = "Light Fighter 23";
const WEAK: &str = "Light Fighter 00";

#[test]
fn training_report_is_consistent_and_beats_chance() {
    let p = predictor();
    let report = &p.artifact().report;
    assert_eq!(
        report.n_train + report.n_test,
        2 * p.history().bouts().len()
    );
    assert!(report.n_test > 0 && report.n_train > report.n_test);

    let best_loss = report.best_scores().log_loss;
    assert!(
        report
            .candidates
            .iter()
            .all(|c| c.scores.log_loss >= best_loss)
    );
    // Mirrored rows: half are labelled 1 by construction.
    assert_eq!(report.baselines.base_rate, 0.5);
    // Outcomes are skill-driven, so both Elo and the model beat a coin flip.
    assert!(
        report.baselines.higher_elo > 0.55,
        "{}",
        report.baselines.higher_elo
    );
    assert!(report.best_scores().accuracy > 0.55, "{report}");
    assert!(
        best_loss < std::f64::consts::LN_2,
        "worse than predicting 50%: {report}"
    );
    assert!(report.method.n_test > 0);
}

#[test]
fn artifact_round_trips_through_disk() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("predictor.json");
    let artifact = predictor().artifact();
    artifact.save(&path).unwrap();
    assert_eq!(&ModelArtifact::load(&path).unwrap(), artifact);
}

#[test]
fn artifact_load_failures_are_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("none.json");
    assert!(matches!(
        ModelArtifact::load(&missing),
        Err(MlError::ModelMissing(_))
    ));

    let garbage = dir.path().join("garbage.json");
    std::fs::write(&garbage, b"{ not json").unwrap();
    assert!(matches!(
        ModelArtifact::load(&garbage),
        Err(MlError::ModelFormat { .. })
    ));

    let old = dir.path().join("old.json");
    let mut json = serde_json::to_value(predictor().artifact()).unwrap();
    json["format_version"] = (FORMAT_VERSION + 1).into();
    std::fs::write(&old, json.to_string()).unwrap();
    assert!(matches!(
        ModelArtifact::load(&old),
        Err(MlError::ModelIncompatible { .. })
    ));
}

fn allowed(verdict: &Verdict) -> (f64, f64, &mma_ml::method::MethodSplit) {
    match verdict {
        Verdict::Allowed {
            prob_a,
            prob_b,
            methods,
            ..
        } => (*prob_a, *prob_b, methods),
        Verdict::Refused { reason, .. } => panic!("refused: {reason}"),
    }
}

#[test]
fn predictions_are_symmetric_and_favour_the_stronger_fighter() {
    let p = predictor();
    let current = SnapshotSelector::Current;
    let ab = p.predict(STRONG, current, WEAK, current).unwrap();
    let ba = p.predict(WEAK, current, STRONG, current).unwrap();
    let (pa, pb, methods) = allowed(&ab.verdict);
    let (qa, _, _) = allowed(&ba.verdict);

    assert!((pa + pb - 1.0).abs() < 1e-12);
    assert!(
        (pa - (1.0 - qa)).abs() < 1e-12,
        "P(A beats B) must equal 1 - P(B beats A)"
    );
    assert!(
        pa > 0.6,
        "the strongest fighter should be favoured, got {pa}"
    );

    let joint: f64 = WinMethod::ALL
        .iter()
        .map(|&m| methods.a.get(m) + methods.b.get(m))
        .sum();
    assert!(
        (joint - 1.0).abs() < 1e-9,
        "six outcomes must sum to 1, got {joint}"
    );
    assert_eq!(ab.a.name, STRONG);
    assert_eq!(ab.a.snapshot_label, "current");
    assert!(ab.a.tale.divisions.iter().any(|d| d == "Lightweight"));
}

#[test]
fn weight_class_rules_refuse_implausible_matchups() {
    let p = predictor();
    let current = SnapshotSelector::Current;
    let refused = |a: &str, b: &str| match p.predict(a, current, b, current).unwrap().verdict {
        Verdict::Refused { distance, .. } => distance,
        Verdict::Allowed { .. } => panic!("{a} vs {b} should be refused"),
    };
    assert_eq!(
        refused(STRONG, "Straw Fighter 03"),
        None,
        "different ladders"
    );
    assert_eq!(
        refused(STRONG, "Heavy Fighter 03"),
        Some(4),
        "lightweight (4) to heavyweight (8)"
    );
}

#[test]
fn snapshot_selectors_resolve_to_labelled_career_points() {
    let p = predictor();
    let timeline = p.timeline(STRONG).unwrap();
    assert!(timeline.windows(2).all(|w| w[0].date <= w[1].date));
    assert_eq!(timeline.iter().filter(|e| e.is_prime).count(), 1);

    let prime = timeline.iter().find(|e| e.is_prime).unwrap();
    let third = &timeline[2];
    let current = SnapshotSelector::Current;

    let at_prime = p
        .predict(STRONG, SnapshotSelector::Prime, WEAK, current)
        .unwrap();
    assert_eq!(at_prime.a.snapshot_label, format!("prime ({})", prime.date));
    assert_eq!(at_prime.a.tale.record, prime.record);

    let at_fight = p
        .predict(
            STRONG,
            SnapshotSelector::Fight(third.fight_id),
            WEAK,
            current,
        )
        .unwrap();
    assert_eq!(
        at_fight.a.snapshot_label,
        format!("as of {} vs {}", third.date, third.opponent)
    );

    let on_date = p
        .predict(
            STRONG,
            SnapshotSelector::OnOrBefore(third.date),
            WEAK,
            current,
        )
        .unwrap();
    assert_eq!(on_date.a.snapshot_label, format!("as of {}", third.date));
}

#[test]
fn lookup_problems_are_reported_as_errors() {
    let p = predictor();
    let current = SnapshotSelector::Current;
    assert_eq!(
        p.predict("Nobody", current, WEAK, current).unwrap_err(),
        PredictError::UnknownFighter("Nobody".into())
    );
    assert_eq!(
        p.predict(WEAK, current, WEAK, current).unwrap_err(),
        PredictError::SameFighter
    );
    assert!(matches!(
        p.predict(STRONG, SnapshotSelector::Fight(-1), WEAK, current),
        Err(PredictError::NoSuchFight { fight_id: -1, .. })
    ));
    assert!(matches!(
        p.predict(
            STRONG,
            SnapshotSelector::OnOrBefore(day("2000-01-01")),
            WEAK,
            current
        ),
        Err(PredictError::NotYetFought { .. })
    ));
}

#[test]
fn training_needs_fights_on_both_sides_of_the_cutoff() {
    let config = TrainingConfig::default();
    let empty = FightHistory::load(&FixtureDb::new().open()).unwrap();
    assert!(matches!(
        train(&empty, &config, |_| {}),
        Err(MlError::NoTrainingData)
    ));

    let before = FightHistory::load(&league_db(day("2019-01-01"), 60).open()).unwrap();
    assert!(matches!(
        train(&before, &config, |_| {}),
        Err(MlError::EmptyTestSet(_))
    ));

    let after = FightHistory::load(&league_db(day("2024-01-01"), 60).open()).unwrap();
    assert!(matches!(
        train(&after, &config, |_| {}),
        Err(MlError::EmptyTrainingSet(_))
    ));
}

#[test]
fn predictor_loads_from_files_and_sees_new_fights_without_retraining() {
    let db = league_db(day("2018-01-01"), 7 * 365);
    let dir = tempfile::tempdir().unwrap();
    let model_path = dir.path().join("predictor.json");
    predictor().artifact().save(&model_path).unwrap();

    let before = Predictor::load(&model_path, db.path()).unwrap();
    let fights_before = before.timeline(WEAK).unwrap().len();

    db.add_fight(&NewFight::new("2025-03-01", WEAK, STRONG).weight_class("Lightweight Bout"));
    let after = Predictor::load(&model_path, db.path()).unwrap();
    assert_eq!(after.timeline(WEAK).unwrap().len(), fights_before + 1);
}
