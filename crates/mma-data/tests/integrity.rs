//! The integrity report against healthy and deliberately damaged fixtures.

use mma_data::IntegrityReport;
use mma_data::fixtures::{FixtureDb, NewFight, NewFighter, NewRound};

/// Two fighters, one champion, one event, one fight with a round each.
fn healthy() -> FixtureDb {
    let db = FixtureDb::new();
    db.add_fighter(&NewFighter {
        career: [Some(4.0); 8],
        ..NewFighter::named("Alpha")
    });
    db.add_fighter(&NewFighter::named("Bravo"));
    db.execute("UPDATE fighters SET was_champion = 1 WHERE name = 'Alpha'");
    let event = db.add_event("UFC 1", Some("2020-01-01"));
    let fight = db.add_fight(&NewFight::new("2020-01-01", "Alpha", "Bravo").event(event, "UFC 1"));
    for (fighter, result) in [("Alpha", "w"), ("Bravo", "l")] {
        db.add_round(&NewRound {
            fight_id: fight,
            fighter: fighter.into(),
            result: result.into(),
            round: 1,
            ..NewRound::default()
        });
    }
    db
}

fn failed(report: &IntegrityReport) -> Vec<&'static str> {
    report
        .checks
        .iter()
        .filter(|c| !c.passed)
        .map(|c| c.name)
        .collect()
}

#[test]
fn a_healthy_database_passes_every_check() {
    let report = IntegrityReport::run(&healthy().open()).unwrap();
    assert_eq!(
        report.table_counts().collect::<Vec<_>>(),
        [
            ("fighters", 2),
            ("events", 1),
            ("fights", 1),
            ("round_stats", 2)
        ]
    );
    assert_eq!(report.coverage.fighters_with_career_stats, 1);
    assert_eq!(report.coverage.fighters_with_round_data, 2);
    assert_eq!(report.coverage.champions, 1);
    assert_eq!(report.coverage.first_event.as_deref(), Some("2020-01-01"));
    assert!(report.passed(), "failed: {:?}", failed(&report));
}

#[test]
fn an_empty_database_fails_the_non_empty_check() {
    let report = IntegrityReport::run(&FixtureDb::new().open()).unwrap();
    assert_eq!(failed(&report), ["all core tables non-empty"]);
}

#[test]
fn damage_is_reported_by_the_matching_checks() {
    let db = healthy();
    // Two event-less fights with no rounds: 2 of 3 lack round data, more
    // than the tolerated max(1, 5% of fights).
    for _ in 0..2 {
        db.add_fight(&NewFight::new("2020-01-01", "Bravo", "Alpha"));
    }
    db.execute(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO round_stats (fight_id, fighter_name, result, round_number, sig_str_pct)
         VALUES (999, 'Ghost', 'x', 1, 1.5);",
    );
    let report = IntegrityReport::run(&db.open()).unwrap();
    assert_eq!(
        failed(&report),
        [
            "no orphan fights (event FK)",
            "no orphan round_stats (fight FK)",
            "at least 95% of fights have round_stats",
            "percentages within 0..1",
            "round results in (w,l,d)",
        ]
    );
    assert!(!report.passed());
}
