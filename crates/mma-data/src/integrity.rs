//! A read-only health report for the database: row counts, coverage and
//! structural integrity checks.

use crate::database::Database;
use crate::error::Result;

/// The tables the report counts, in display order.
pub const TABLES: [&str; 4] = ["fighters", "events", "fights", "round_stats"];

/// The most fights that may lack per-round data, as a share of all fights.
const MAX_FIGHTS_WITHOUT_ROUNDS: f64 = 0.05;

/// Everything `mma-cli verify` reports.
#[derive(Debug, Clone, PartialEq)]
pub struct IntegrityReport {
    /// Row count per table, aligned with [`TABLES`].
    pub counts: [i64; 4],
    /// How much of the data is filled in.
    pub coverage: Coverage,
    /// Each structural check and whether it passed.
    pub checks: Vec<Check>,
}

/// How much of the data is filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coverage {
    /// Fighters with career averages.
    pub fighters_with_career_stats: i64,
    /// Distinct fighters with per-round rows.
    pub fighters_with_round_data: i64,
    /// Fighters who have held a title.
    pub champions: i64,
    /// The earliest event date.
    pub first_event: Option<String>,
    /// The latest event date.
    pub last_event: Option<String>,
}

/// One named integrity check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// What was checked.
    pub name: &'static str,
    /// Whether it held.
    pub passed: bool,
    /// Supporting numbers, when useful.
    pub detail: Option<String>,
}

impl IntegrityReport {
    /// Runs every count, coverage query and check against `db`.
    pub fn run(db: &Database) -> Result<Self> {
        let mut counts = [0; 4];
        for (count, table) in counts.iter_mut().zip(TABLES) {
            *count = db.scalar(&format!("SELECT COUNT(*) FROM {table}"))?;
        }
        let coverage = Coverage {
            fighters_with_career_stats: db
                .scalar("SELECT COUNT(*) FROM fighters WHERE slpm IS NOT NULL")?,
            fighters_with_round_data: db
                .scalar("SELECT COUNT(DISTINCT fighter_name) FROM round_stats")?,
            champions: db.scalar("SELECT COUNT(*) FROM fighters WHERE was_champion = 1")?,
            first_event: db.scalar("SELECT MIN(date) FROM events")?,
            last_event: db.scalar("SELECT MAX(date) FROM events")?,
        };
        let checks = run_checks(db, &counts)?;
        Ok(Self {
            counts,
            coverage,
            checks,
        })
    }

    /// Each table with its row count, in display order.
    pub fn table_counts(&self) -> impl Iterator<Item = (&'static str, i64)> + '_ {
        TABLES.into_iter().zip(self.counts)
    }

    /// Whether every check passed.
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.passed)
    }
}

fn run_checks(db: &Database, counts: &[i64; 4]) -> Result<Vec<Check>> {
    let none = |sql: &str| -> Result<bool> { Ok(db.scalar::<i64>(sql)? == 0) };
    let check = |name, passed| Check {
        name,
        passed,
        detail: None,
    };
    let fights = counts[2];
    let fights_without_rounds: i64 = db.scalar(
        "SELECT COUNT(*) FROM fights f \
         WHERE NOT EXISTS (SELECT 1 FROM round_stats r WHERE r.fight_id = f.fight_id)",
    )?;
    let allowed_without_rounds = (fights as f64 * MAX_FIGHTS_WITHOUT_ROUNDS).max(1.0);

    Ok(vec![
        check("all core tables non-empty", counts.iter().all(|&n| n > 0)),
        check(
            "no orphan fights (event FK)",
            none(
                "SELECT COUNT(*) FROM fights f LEFT JOIN events e ON f.event_id = e.event_id \
                 WHERE e.event_id IS NULL",
            )?,
        ),
        check(
            "no orphan round_stats (fight FK)",
            none(
                "SELECT COUNT(*) FROM round_stats r LEFT JOIN fights f ON r.fight_id = f.fight_id \
                 WHERE f.fight_id IS NULL",
            )?,
        ),
        check(
            "no duplicate fighter names",
            none(
                "SELECT COUNT(*) FROM (SELECT name FROM fighters GROUP BY name HAVING COUNT(*) > 1)",
            )?,
        ),
        check(
            "no duplicate event titles",
            none(
                "SELECT COUNT(*) FROM (SELECT title FROM events GROUP BY title HAVING COUNT(*) > 1)",
            )?,
        ),
        Check {
            name: "at least 95% of fights have round_stats",
            passed: fights_without_rounds as f64 <= allowed_without_rounds,
            detail: Some(format!("{fights_without_rounds} fights without round rows")),
        },
        check(
            "percentages within 0..1",
            none(
                "SELECT COUNT(*) FROM round_stats \
                 WHERE sig_str_pct < 0 OR sig_str_pct > 1 OR td_pct < 0 OR td_pct > 1",
            )?,
        ),
        check(
            "round results in (w,l,d)",
            none("SELECT COUNT(*) FROM round_stats WHERE result NOT IN ('w', 'l', 'd')")?,
        ),
    ])
}
