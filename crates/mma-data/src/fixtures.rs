//! Test fixtures: a throwaway, schema-faithful database you can write to.
//!
//! The schema comes from `schema.sql`, a copy of the Go scraper's DDL. A test
//! in this crate fails if the two ever drift apart.
//!
//! ```
//! use mma_data::fixtures::{FixtureDb, NewFight, NewFighter};
//!
//! let db = FixtureDb::new();
//! db.add_fighter(&NewFighter::named("Alpha"));
//! db.add_fighter(&NewFighter::named("Bravo"));
//! db.add_fight(&NewFight::new("2020-01-01", "Alpha", "Bravo"));
//! let read_only = db.open();
//! assert_eq!(read_only.fights().unwrap().len(), 1);
//! ```

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use tempfile::TempDir;

use crate::Database;

/// The scraper's schema DDL.
pub const SCHEMA_SQL: &str = include_str!("schema.sql");

/// A temporary on-disk database holding the full schema.
///
/// The file (and its directory) is deleted when the fixture is dropped.
pub struct FixtureDb {
    _dir: TempDir,
    path: PathBuf,
    conn: Connection,
}

impl Default for FixtureDb {
    fn default() -> Self {
        Self::new()
    }
}

impl FixtureDb {
    /// Creates an empty database with the scraper's schema.
    ///
    /// # Panics
    /// Panics if the temp directory or database cannot be created; fixtures
    /// are only used in tests, where a panic is the right failure mode.
    pub fn new() -> Self {
        let dir = tempfile::tempdir().expect("create temp dir");
        let path = dir.path().join("ufc.db");
        let conn = Connection::open(&path).expect("create fixture db");
        conn.execute_batch(SCHEMA_SQL).expect("apply schema");
        Self {
            _dir: dir,
            path,
            conn,
        }
    }

    /// Path of the database file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Opens a read-only [`Database`] over the fixture.
    pub fn open(&self) -> Database {
        Database::open(&self.path).expect("open fixture read-only")
    }

    /// Runs raw SQL against the writable connection.
    pub fn execute(&self, sql: &str) {
        self.conn.execute_batch(sql).expect("fixture sql");
    }

    /// Inserts a fighter and returns its id.
    pub fn add_fighter(&self, f: &NewFighter) -> i64 {
        self.conn
            .execute(
                "INSERT INTO fighters (name, height_in, weight_lbs, reach_in, stance, \
                 date_of_birth, wins, losses, draws, no_contests, slpm, str_acc, sapm, \
                 str_def, td_avg, td_acc, td_def, sub_avg) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, \
                 ?16, ?17, ?18)",
                params![
                    f.name,
                    f.height_in,
                    f.weight_lbs,
                    f.reach_in,
                    f.stance,
                    f.date_of_birth,
                    f.wins,
                    f.losses,
                    f.draws,
                    f.no_contests,
                    f.career[0],
                    f.career[1],
                    f.career[2],
                    f.career[3],
                    f.career[4],
                    f.career[5],
                    f.career[6],
                    f.career[7],
                ],
            )
            .expect("insert fighter");
        self.conn.last_insert_rowid()
    }

    /// Inserts an event and returns its id.
    pub fn add_event(&self, title: &str, date: Option<&str>) -> i64 {
        self.conn
            .execute(
                "INSERT INTO events (title, date, location) VALUES (?1, ?2, 'Testville')",
                params![title, date],
            )
            .expect("insert event");
        self.conn.last_insert_rowid()
    }

    /// Inserts a fight and returns its id.
    pub fn add_fight(&self, f: &NewFight) -> i64 {
        self.conn
            .execute(
                "INSERT INTO fights (event_id, event_name, date, winner_name, loser_name, \
                 weight_class, title_bout, method, round_ended, time_ended, referee) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 3, 300, 'Ref')",
                params![
                    f.event_id,
                    f.event_name,
                    f.date,
                    f.winner,
                    f.loser,
                    f.weight_class,
                    i64::from(f.title_bout),
                    f.method,
                ],
            )
            .expect("insert fight");
        self.conn.last_insert_rowid()
    }

    /// Inserts one round-stats row.
    pub fn add_round(&self, r: &NewRound) {
        self.conn
            .execute(
                "INSERT INTO round_stats (fight_id, fighter_name, result, round_number, \
                 knockdowns, sub_attempts, control_time, sig_str_landed, head_landed, \
                 body_landed, leg_landed) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    r.fight_id,
                    r.fighter,
                    r.result,
                    r.round,
                    r.knockdowns,
                    r.sub_attempts,
                    r.control_time,
                    r.sig_str_landed,
                    r.head_landed,
                    r.body_landed,
                    r.leg_landed,
                ],
            )
            .expect("insert round");
    }
}

/// Column values for a new `fighters` row. Start from [`NewFighter::named`].
#[derive(Debug, Clone, Default)]
#[allow(missing_docs)]
pub struct NewFighter {
    pub name: String,
    pub height_in: Option<i64>,
    pub weight_lbs: Option<i64>,
    pub reach_in: Option<i64>,
    pub stance: Option<String>,
    pub date_of_birth: Option<String>,
    pub wins: i64,
    pub losses: i64,
    pub draws: i64,
    pub no_contests: i64,
    /// `[slpm, str_acc, sapm, str_def, td_avg, td_acc, td_def, sub_avg]`.
    pub career: [Option<f64>; 8],
}

impl NewFighter {
    /// A fighter with only a name set.
    pub fn named(name: &str) -> Self {
        Self {
            name: name.to_string(),
            ..Self::default()
        }
    }
}

/// Column values for a new `fights` row. Start from [`NewFight::new`].
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub struct NewFight {
    pub event_id: Option<i64>,
    pub event_name: Option<String>,
    pub date: Option<String>,
    pub winner: Option<String>,
    pub loser: Option<String>,
    pub weight_class: Option<String>,
    pub title_bout: bool,
    pub method: Option<String>,
}

impl NewFight {
    /// A decision win for `winner` over `loser` at lightweight on `date`.
    pub fn new(date: &str, winner: &str, loser: &str) -> Self {
        Self {
            event_id: None,
            event_name: None,
            date: Some(date.to_string()),
            winner: Some(winner.to_string()),
            loser: Some(loser.to_string()),
            weight_class: Some("Lightweight Bout".to_string()),
            title_bout: false,
            method: Some("Decision - Unanimous".to_string()),
        }
    }

    /// Sets the method string.
    pub fn method(mut self, method: &str) -> Self {
        self.method = Some(method.to_string());
        self
    }

    /// Sets the weight-class string.
    pub fn weight_class(mut self, weight_class: &str) -> Self {
        self.weight_class = Some(weight_class.to_string());
        self
    }

    /// Attaches the fight to an event.
    pub fn event(mut self, event_id: i64, event_name: &str) -> Self {
        self.event_id = Some(event_id);
        self.event_name = Some(event_name.to_string());
        self
    }
}

/// Column values for a new `round_stats` row.
#[derive(Debug, Clone, Default)]
#[allow(missing_docs)]
pub struct NewRound {
    pub fight_id: i64,
    pub fighter: String,
    pub result: String,
    pub round: i64,
    pub knockdowns: i64,
    pub sub_attempts: i64,
    pub control_time: i64,
    pub sig_str_landed: i64,
    pub head_landed: i64,
    pub body_landed: i64,
    pub leg_landed: i64,
}
