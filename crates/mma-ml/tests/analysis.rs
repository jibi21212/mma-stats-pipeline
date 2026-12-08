//! End-to-end: a synthetic roster in a real SQLite file goes through the
//! style analysis and its files are checked against their published layout.

use mma_data::fixtures::{FixtureDb, NewFight, NewFighter, NewRound};
use mma_ml::analysis::style::{N_STYLE, STYLE_FEATURES};
use mma_ml::analysis::{
    Analysis, AnalysisConfig, AnalysisError, ArchetypeConfig, ClusterCount, CorrelationMethod,
    StyleFilter, StyleMatrix, output, plots,
};

/// Strikers (even index) and grapplers (odd index), 15 of each.
const MAIN: usize = 30;

fn main_name(i: usize) -> String {
    format!("Fighter{i:02}")
}

fn is_striker(i: usize) -> bool {
    i.is_multiple_of(2)
}

/// 30 fighters with round data in two clear styles, 2 with too few bouts and
/// 3 without round data, so every filter has something to remove.
fn roster() -> FixtureDb {
    let db = FixtureDb::new();
    for i in 0..MAIN {
        let height = 64 + (i % 10) as i64;
        let career = if is_striker(i) {
            [6.0, 0.55, 3.0, 0.6, 0.3, 0.2, 0.7, 0.1]
        } else {
            [2.5, 0.4, 2.0, 0.5, 4.5, 0.5, 0.6, 1.5]
        };
        let jitter = i as f64 * 0.01;
        db.add_fighter(&NewFighter {
            height_in: (i != 7).then_some(height),
            reach_in: Some(height + 2),
            weight_lbs: Some(155),
            wins: 5,
            losses: 1,
            career: career.map(|v| Some(v + jitter)),
            ..NewFighter::named(&main_name(i))
        });
    }
    for name in ["LowA", "LowB"] {
        db.add_fighter(&NewFighter {
            wins: 1,
            career: [Some(3.0); 8],
            ..NewFighter::named(name)
        });
    }
    for name in ["NoRoundA", "NoRoundB", "NoRoundC"] {
        db.add_fighter(&NewFighter {
            wins: 4,
            losses: 2,
            career: [Some(3.0); 8],
            ..NewFighter::named(name)
        });
    }

    for i in 0..MAIN {
        let opponent = main_name((i + 1) % MAIN);
        let method = if is_striker(i) {
            "KO/TKO"
        } else {
            "Decision - Unanimous"
        };
        let fight =
            db.add_fight(&NewFight::new("2020-01-01", &main_name(i), &opponent).method(method));
        for round in 1..=3 {
            db.add_round(&if is_striker(i) {
                NewRound {
                    fight_id: fight,
                    fighter: main_name(i),
                    result: "w".into(),
                    round,
                    knockdowns: 1,
                    sig_str_landed: 30,
                    head_landed: 20,
                    body_landed: 6,
                    leg_landed: 4,
                    ..NewRound::default()
                }
            } else {
                NewRound {
                    fight_id: fight,
                    fighter: main_name(i),
                    result: "w".into(),
                    round,
                    sub_attempts: 1,
                    control_time: 150,
                    sig_str_landed: 8,
                    head_landed: 4,
                    body_landed: 2,
                    leg_landed: 2,
                    ..NewRound::default()
                }
            });
        }
    }
    // Fighter00 also wins by DQ: a decisive win, but not a finish.
    db.add_fight(&NewFight::new("2020-02-01", &main_name(0), &main_name(5)).method("DQ"));
    // An unplayed bout lists names but no method: it must count for nothing.
    db.add_fight(&NewFight {
        method: None,
        ..NewFight::new("2030-01-01", &main_name(1), &main_name(3))
    });
    db
}

fn matrix(db: &FixtureDb, filter: &StyleFilter) -> StyleMatrix {
    let db = db.open();
    StyleMatrix::build(
        &db.fighters().unwrap(),
        &db.fights().unwrap(),
        &db.round_stats().unwrap(),
        filter,
    )
    .unwrap()
}

fn column(name: &str) -> usize {
    STYLE_FEATURES.iter().position(|f| f.name == name).unwrap()
}

fn row<'a>(m: &'a StyleMatrix, name: &str) -> &'a [f64; N_STYLE] {
    let i = m
        .names()
        .iter()
        .position(|n| n == name)
        .expect("fighter kept");
    &m.rows()[i]
}

#[test]
fn filters_drop_thin_records_and_missing_round_data() {
    let db = roster();
    let default = matrix(&db, &StyleFilter::default());
    assert_eq!(default.len(), MAIN);
    assert!(
        !default
            .names()
            .iter()
            .any(|n| n.starts_with("Low") || n.starts_with("NoRound"))
    );

    let with_roundless = StyleFilter {
        require_round_data: false,
        ..StyleFilter::default()
    };
    assert_eq!(matrix(&db, &with_roundless).len(), MAIN + 3);

    let everyone = StyleFilter {
        min_fights: 1,
        ..with_roundless
    };
    assert_eq!(matrix(&db, &everyone).len(), MAIN + 5);
}

#[test]
fn derived_features_follow_their_definitions() {
    let m = matrix(&roster(), &StyleFilter::default());
    let f00 = row(&m, "Fighter00");
    assert!((f00[column("win_rate")] - 5.0 / 6.0).abs() < 1e-12);
    // One KO and one DQ win: half the decisive wins were finishes.
    assert_eq!(f00[column("finish_rate")], 0.5);
    // Fighter01 only won on points; its unplayed bout is ignored.
    assert_eq!(row(&m, "Fighter01")[column("finish_rate")], 0.0);
    // Per round: 30 landed, targets 20/6/4 of 30, one knockdown.
    assert_eq!(f00[column("avg_sig_str_landed")], 30.0);
    assert!((f00[column("head_share")] - 20.0 / 30.0).abs() < 1e-12);
    assert!((f00[column("leg_share")] - 4.0 / 30.0).abs() < 1e-12);
    assert_eq!(f00[column("knockdown_rate")], 1.0);
    assert_eq!(row(&m, "Fighter01")[column("avg_control_time")], 150.0);
    // Fighter07 has no height: it takes the median of the other 29 heights.
    let mut heights: Vec<f64> = (0..MAIN)
        .filter(|&i| i != 7)
        .map(|i| (64 + i % 10) as f64)
        .collect();
    heights.sort_by(f64::total_cmp);
    assert_eq!(
        row(&m, "Fighter07")[column("height_in")],
        heights[heights.len() / 2]
    );
}

#[test]
fn two_archetypes_separate_strikers_from_grapplers() {
    let db = roster();
    let config = AnalysisConfig {
        archetypes: ArchetypeConfig {
            clusters: ClusterCount::Fixed(2),
            ..ArchetypeConfig::default()
        },
        ..AnalysisConfig::default()
    };
    let analysis = Analysis::from_database(&db.open(), &config).unwrap();
    let a = &analysis.archetypes;
    let label_of = |name: &str| {
        a.labels[analysis
            .matrix
            .names()
            .iter()
            .position(|n| n == name)
            .unwrap()]
    };
    let striker = label_of("Fighter00");
    let grappler = label_of("Fighter01");
    assert_ne!(striker, grappler);
    for i in 0..MAIN {
        let expected = if is_striker(i) { striker } else { grappler };
        assert_eq!(label_of(&main_name(i)), expected, "{}", main_name(i));
    }
    assert_eq!(a.ward_labels, a.labels, "Ward agrees on separated styles");
    assert_eq!(a.profiles.iter().map(|p| p.size).sum::<usize>(), MAIN);

    // reach is height + 2 (one height imputed), so they correlate almost
    // perfectly.
    let r = analysis
        .pearson
        .get(column("height_in"), column("reach_in"))
        .unwrap();
    assert!(r > 0.95, "r = {r}");
    // The reported pairs are the strongest of each method, Pearson first.
    let methods: Vec<_> = analysis.top_correlations.iter().map(|p| p.method).collect();
    let split = methods
        .iter()
        .position(|m| *m == CorrelationMethod::Spearman)
        .unwrap();
    assert!(
        methods[..split]
            .iter()
            .all(|m| *m == CorrelationMethod::Pearson)
    );
    assert!(
        methods[split..]
            .iter()
            .all(|m| *m == CorrelationMethod::Spearman)
    );
}

#[test]
fn every_output_is_written_with_its_published_layout() {
    let db = roster();
    let analysis = Analysis::from_database(&db.open(), &AnalysisConfig::default()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("analysis");
    let written = output::write_all(&analysis, &out).unwrap();

    let names: Vec<&str> = written
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            output::FIGHTER_CLUSTERS,
            output::CLUSTER_PROFILES,
            output::CORRELATIONS,
            output::ASSOCIATION_RULES,
            plots::PCA_SCATTER,
            plots::DENDROGRAM,
            plots::SILHOUETTE,
            plots::CORRELATION_HEATMAP,
        ]
    );

    let header = |file: &str| {
        let mut reader = csv::Reader::from_path(out.join(file)).unwrap();
        let header: Vec<String> = reader.headers().unwrap().iter().map(String::from).collect();
        (header, reader.records().count())
    };
    let (clusters, fighters) = header(output::FIGHTER_CLUSTERS);
    assert_eq!(
        clusters,
        [
            "name",
            "cluster",
            "ward_cluster",
            "slpm",
            "str_acc",
            "td_avg",
            "sub_avg",
            "win_rate",
            "finish_rate",
            "avg_control_time"
        ]
    );
    assert_eq!(fighters, MAIN);
    let (profiles, clusters) = header(output::CLUSTER_PROFILES);
    assert_eq!(profiles[..3], ["cluster", "size", "archetype_label"]);
    assert_eq!(profiles.len(), 3 + N_STYLE);
    assert_eq!(clusters, 6);
    let (correlations, _) = header(output::CORRELATIONS);
    assert_eq!(
        correlations,
        [
            "feature_a",
            "feature_b",
            "correlation",
            "method",
            "abs_correlation"
        ]
    );
    let (rules, _) = header(output::ASSOCIATION_RULES);
    assert_eq!(
        rules,
        [
            "antecedents",
            "consequents",
            "support",
            "confidence",
            "lift",
            "leverage",
            "conviction"
        ]
    );

    for chart in [
        plots::PCA_SCATTER,
        plots::DENDROGRAM,
        plots::SILHOUETTE,
        plots::CORRELATION_HEATMAP,
    ] {
        let svg = std::fs::read_to_string(out.join(chart)).unwrap();
        assert!(
            svg.trim_start().starts_with("<svg") && svg.trim_end().ends_with("</svg>"),
            "{chart}"
        );
    }
}

#[test]
fn unusable_inputs_fail_with_specific_errors() {
    let empty = FixtureDb::new();
    let result = Analysis::from_database(&empty.open(), &AnalysisConfig::default());
    assert!(matches!(result, Err(AnalysisError::NoFighters)));

    let strict = AnalysisConfig {
        filter: StyleFilter {
            min_fights: 100,
            ..StyleFilter::default()
        },
        ..AnalysisConfig::default()
    };
    let result = Analysis::from_database(&roster().open(), &strict);
    assert!(matches!(
        result,
        Err(AnalysisError::TooFewFighters { kept: 0, .. })
    ));

    let too_many = AnalysisConfig {
        archetypes: ArchetypeConfig {
            clusters: ClusterCount::Fixed(31),
            ..ArchetypeConfig::default()
        },
        ..AnalysisConfig::default()
    };
    let result = Analysis::from_database(&roster().open(), &too_many);
    assert!(matches!(
        result,
        Err(AnalysisError::InvalidClusterCount {
            k: 31,
            fighters: 30
        })
    ));
}

/// A sweep range holding no k of at least 2 evaluates nothing, so it is an
/// error rather than a report about a k that was never tried.
#[test]
fn empty_sweep_ranges_are_rejected() {
    let db = roster();
    for (low, high) in [(9, 3), (0, 1)] {
        let config = AnalysisConfig {
            archetypes: ArchetypeConfig {
                sweep: low..=high,
                ..ArchetypeConfig::default()
            },
            ..AnalysisConfig::default()
        };
        let error = Analysis::from_database(&db.open(), &config).expect_err("empty sweep");
        assert!(error.to_string().contains("k sweep"), "{error}");
    }
}
