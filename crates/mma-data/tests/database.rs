//! Integration tests for the read-only database layer against a real SQLite fixture.

use mma_data::fixtures::{FixtureDb, NewFight, NewFighter, NewRound};
use mma_data::{DataError, Database};

fn seeded() -> FixtureDb {
    let db = FixtureDb::new();
    for name in ["alpha", "Bravo", "Charlie"] {
        db.add_fighter(&NewFighter {
            career: [
                Some(4.0),
                Some(0.5),
                None,
                Some(0.6),
                Some(1.0),
                None,
                Some(0.7),
                Some(0.2),
            ],
            ..NewFighter::named(name)
        });
    }
    let old = db.add_event("UFC 100: Old Card", Some("2009-07-11"));
    let new = db.add_event("UFC Fight Night: New", Some("2024-03-02"));
    db.add_event("UFC 999: Future", Some("2999-01-01"));
    db.add_event("Undated", None);

    let f1 = db.add_fight(&NewFight::new("2009-07-11", "alpha", "Bravo").event(old, "UFC 100"));
    db.add_fight(&NewFight::new("2024-03-02", "Charlie", "alpha").event(new, "FN"));
    for round in [2, 1] {
        db.add_round(&NewRound {
            fight_id: f1,
            fighter: "alpha".into(),
            result: "w".into(),
            round,
            ..NewRound::default()
        });
    }
    db
}

#[test]
fn open_reports_missing_file_distinctly() {
    let err = Database::open(std::path::Path::new("/definitely/not/here.db"))
        .err()
        .expect("missing file must fail");
    assert!(matches!(err, DataError::NotFound(_)), "{err}");
}

#[test]
fn database_is_read_only() {
    let fixture = seeded();
    let db = fixture.open();
    let result: Result<i64, _> = db.scalar("DELETE FROM fighters RETURNING 1");
    assert!(result.is_err(), "writes must be rejected");
}

#[test]
fn fighters_are_sorted_case_insensitively() {
    let fixture = seeded();
    let names: Vec<_> = fixture
        .open()
        .fighters()
        .unwrap()
        .into_iter()
        .map(|f| f.name)
        .collect();
    assert_eq!(names, ["alpha", "Bravo", "Charlie"]);
}

#[test]
fn fighter_lookup_and_radar_axes() {
    let fixture = seeded();
    let db = fixture.open();
    assert!(db.fighter("Nobody").unwrap().is_none());
    assert_eq!(db.fighter("Bravo").unwrap().unwrap().name, "Bravo");

    let radar = db.radar_stats().unwrap();
    assert_eq!(radar[0].name, "alpha");
    // [slpm, str_acc, str_def, td_avg, td_def, sub_avg]
    assert_eq!(
        radar[0].axes,
        [
            Some(4.0),
            Some(0.5),
            Some(0.6),
            Some(1.0),
            Some(0.7),
            Some(0.2)
        ]
    );
}

#[test]
fn events_are_newest_first_with_undated_last() {
    let fixture = seeded();
    let titles: Vec<_> = fixture
        .open()
        .events()
        .unwrap()
        .into_iter()
        .map(|e| e.title)
        .collect();
    assert_eq!(
        titles,
        [
            "UFC 999: Future",
            "UFC Fight Night: New",
            "UFC 100: Old Card",
            "Undated"
        ]
    );
}

#[test]
fn latest_numbered_card_prefers_numbered_titles() {
    let fixture = seeded();
    let card = fixture.open().latest_numbered_card().unwrap().unwrap();
    assert_eq!(card.number, Some(999));
}

#[test]
fn latest_card_falls_back_to_any_event() {
    let fixture = FixtureDb::new();
    assert!(fixture.open().latest_numbered_card().unwrap().is_none());
    fixture.add_event("Bellator 1", Some("2020-01-01"));
    let card = fixture.open().latest_numbered_card().unwrap().unwrap();
    assert_eq!((card.title.as_str(), card.number), ("Bellator 1", None));
}

#[test]
fn next_event_on_or_after_picks_the_earliest_future_event() {
    let fixture = seeded();
    let db = fixture.open();
    let next = db.next_event_on_or_after("2024-01-01").unwrap().unwrap();
    assert_eq!(next.title, "UFC Fight Night: New");
    assert!(db.next_event_on_or_after("3000-01-01").unwrap().is_none());
}

#[test]
fn next_event_breaks_same_day_ties_by_the_latest_insert() {
    let fixture = FixtureDb::new();
    fixture.add_event("UFC Far Future", Some("2099-03-01"));
    fixture.add_event("UFC Next", Some("2099-01-10"));
    fixture.add_event("UFC Same Day Later Insert", Some("2099-01-10"));
    fixture.add_event("UFC Undated", None);
    let next = fixture
        .open()
        .next_event_on_or_after("2099-01-01")
        .unwrap()
        .unwrap();
    assert_eq!(next.title, "UFC Same Day Later Insert");
}

#[test]
fn fight_queries_order_and_filter() {
    let fixture = seeded();
    let db = fixture.open();

    let all: Vec<_> = db
        .fights()
        .unwrap()
        .into_iter()
        .map(|f| f.date.unwrap())
        .collect();
    assert_eq!(all, ["2009-07-11", "2024-03-02"], "oldest first");

    let alpha = db.fights_for_fighter("alpha").unwrap();
    assert_eq!(alpha.len(), 2);
    assert_eq!(alpha[0].date.as_deref(), Some("2024-03-02"), "newest first");

    let card = db.fights_for_event(alpha[1].event_id.unwrap()).unwrap();
    assert_eq!(card[0].fighter_names(), Some(("alpha", "Bravo")));
}

#[test]
fn fighter_names_are_trimmed_and_both_required() {
    let fixture = seeded();
    let mut fight = fixture.open().fights().unwrap().remove(0);

    fight.winner_name = Some("  Israel Adesanya  ".into());
    fight.loser_name = Some("Robert Whittaker".into());
    assert_eq!(
        fight.fighter_names(),
        Some(("Israel Adesanya", "Robert Whittaker"))
    );

    fight.loser_name = Some("   ".into());
    assert_eq!(fight.fighter_names(), None);

    fight.winner_name = None;
    fight.loser_name = Some("Robert Whittaker".into());
    assert_eq!(fight.fighter_names(), None);
}

#[test]
fn rounds_are_ordered_by_round_number() {
    let fixture = seeded();
    let db = fixture.open();
    let fight_id = db.fights().unwrap()[0].fight_id;
    let rounds: Vec<_> = db
        .rounds_for_fight(fight_id)
        .unwrap()
        .into_iter()
        .map(|r| r.round_number.unwrap())
        .collect();
    assert_eq!(rounds, [1, 2]);
    assert_eq!(db.round_stats().unwrap().len(), 2);
}

#[test]
fn summary_counts_rows_and_date_span() {
    let fixture = seeded();
    let summary = fixture.open().summary().unwrap();
    assert_eq!(
        (
            summary.n_fighters,
            summary.n_events,
            summary.n_fights,
            summary.n_round_stats
        ),
        (3, 4, 2, 2)
    );
    assert_eq!(summary.earliest_event.as_deref(), Some("2009-07-11"));
    assert_eq!(summary.latest_event.as_deref(), Some("2999-01-01"));
}
