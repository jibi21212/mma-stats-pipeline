use std::cmp::Ordering;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Params, Row};

use crate::card::parse_card_number;
use crate::error::{DataError, Result};
use crate::rows::{self, EVENT_COLUMNS, FIGHT_COLUMNS, FIGHTER_COLUMNS, ROUND_STAT_COLUMNS};
use crate::schema::{
    DbSummary, Event, Fight, Fighter, LatestCard, RadarStats, RoundStat, chronological_key,
};

/// Orders events newest first, with undated rows last and the
/// primary key as a deterministic tie-breaker.
const NEWEST_EVENT_FIRST: &str = "date IS NULL, date DESC, event_id DESC";

fn oldest_first(a: &Fight, b: &Fight) -> Ordering {
    chronological_key(&a.date, a.fight_id).cmp(&chronological_key(&b.date, b.fight_id))
}

/// A read-only connection to the UFC stats database.
///
/// The connection is opened with `SQLITE_OPEN_READ_ONLY`, so nothing in the
/// Rust code base can modify the scraper's data by accident.
pub struct Database {
    conn: Connection,
}

impl Database {
    /// Opens the database at `path` read-only.
    ///
    /// Returns [`DataError::NotFound`] when the file does not exist yet, which
    /// lets callers distinguish "never scraped" from a corrupt database.
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err(DataError::NotFound(path.to_path_buf()));
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags).map_err(|source| DataError::Open {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(Self { conn })
    }

    // ------------------------------------------------------------------ //
    // Fighters
    // ------------------------------------------------------------------ //

    /// Every fighter, ordered by name (case-insensitive).
    pub fn fighters(&self) -> Result<Vec<Fighter>> {
        let sql = format!("SELECT {FIGHTER_COLUMNS} FROM fighters ORDER BY name COLLATE NOCASE");
        self.query_all(&sql, [], rows::fighter)
    }

    /// The fighter with exactly this name, if any.
    pub fn fighter(&self, name: &str) -> Result<Option<Fighter>> {
        let sql = format!("SELECT {FIGHTER_COLUMNS} FROM fighters WHERE name = ?1 LIMIT 1");
        self.query_optional(&sql, [name], rows::fighter)
    }

    /// Radar-axis career averages for every fighter, ordered by name.
    pub fn radar_stats(&self) -> Result<Vec<RadarStats>> {
        let sql = "SELECT name, slpm, str_acc, str_def, td_avg, td_def, sub_avg \
                   FROM fighters ORDER BY name COLLATE NOCASE";
        self.query_all(sql, [], |row| {
            Ok(RadarStats {
                name: row.get(0)?,
                axes: [
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ],
            })
        })
    }

    // ------------------------------------------------------------------ //
    // Events
    // ------------------------------------------------------------------ //

    /// Every event, newest first.
    pub fn events(&self) -> Result<Vec<Event>> {
        let sql = format!("SELECT {EVENT_COLUMNS} FROM events ORDER BY {NEWEST_EVENT_FIRST}");
        self.query_all(&sql, [], rows::event)
    }

    /// The newest numbered card (`"UFC <n>"`), falling back to the newest event
    /// of any kind. `None` only when there are no events at all.
    pub fn latest_numbered_card(&self) -> Result<Option<LatestCard>> {
        let numbered = format!(
            "SELECT {EVENT_COLUMNS} FROM events WHERE title GLOB 'UFC [0-9]*' \
             ORDER BY {NEWEST_EVENT_FIRST} LIMIT 1"
        );
        let any =
            format!("SELECT {EVENT_COLUMNS} FROM events ORDER BY {NEWEST_EVENT_FIRST} LIMIT 1");

        let event = match self.query_optional(&numbered, [], rows::event)? {
            Some(event) => event,
            None => match self.query_optional(&any, [], rows::event)? {
                Some(event) => event,
                None => return Ok(None),
            },
        };
        Ok(Some(LatestCard {
            number: parse_card_number(&event.title),
            event_id: event.event_id,
            title: event.title,
            date: event.date,
            location: event.location,
        }))
    }

    /// The next scheduled event on or after today's local date.
    pub fn next_upcoming_event(&self) -> Result<Option<Event>> {
        let today: String = self
            .conn
            .query_row("SELECT date('now', 'localtime')", [], |row| row.get(0))?;
        self.next_event_on_or_after(&today)
    }

    /// The earliest dated event on or after the ISO date `day`.
    pub fn next_event_on_or_after(&self, day: &str) -> Result<Option<Event>> {
        let sql = format!(
            "SELECT {EVENT_COLUMNS} FROM events \
             WHERE date IS NOT NULL AND date <> '' AND date >= ?1 \
             ORDER BY date ASC, event_id DESC LIMIT 1"
        );
        self.query_optional(&sql, [day], rows::event)
    }

    // ------------------------------------------------------------------ //
    // Fights and rounds
    // ------------------------------------------------------------------ //

    /// Every fight, oldest first (see [`chronological_key`]).
    pub fn fights(&self) -> Result<Vec<Fight>> {
        let sql = format!("SELECT {FIGHT_COLUMNS} FROM fights");
        let mut fights = self.query_all(&sql, [], rows::fight)?;
        fights.sort_by(oldest_first);
        Ok(fights)
    }

    /// Every fight `name` took part in, newest first.
    pub fn fights_for_fighter(&self, name: &str) -> Result<Vec<Fight>> {
        let sql =
            format!("SELECT {FIGHT_COLUMNS} FROM fights WHERE winner_name = ?1 OR loser_name = ?1");
        let mut fights = self.query_all(&sql, [name], rows::fight)?;
        fights.sort_by(|a, b| oldest_first(b, a));
        Ok(fights)
    }

    /// The fights on one event, in card (storage) order.
    pub fn fights_for_event(&self, event_id: i64) -> Result<Vec<Fight>> {
        let sql =
            format!("SELECT {FIGHT_COLUMNS} FROM fights WHERE event_id = ?1 ORDER BY fight_id");
        self.query_all(&sql, [event_id], rows::fight)
    }

    /// Every `round_stats` row.
    pub fn round_stats(&self) -> Result<Vec<RoundStat>> {
        let sql = format!("SELECT {ROUND_STAT_COLUMNS} FROM round_stats ORDER BY round_stat_id");
        self.query_all(&sql, [], rows::round_stat)
    }

    /// The per-round rows of one fight, ordered by fighter then round.
    pub fn rounds_for_fight(&self, fight_id: i64) -> Result<Vec<RoundStat>> {
        let sql = format!(
            "SELECT {ROUND_STAT_COLUMNS} FROM round_stats WHERE fight_id = ?1 \
             ORDER BY fighter_name COLLATE NOCASE, round_number, round_stat_id"
        );
        self.query_all(&sql, [fight_id], rows::round_stat)
    }

    // ------------------------------------------------------------------ //
    // Summary
    // ------------------------------------------------------------------ //

    /// Row counts for every table plus the span of event dates.
    pub fn summary(&self) -> Result<DbSummary> {
        Ok(DbSummary {
            n_fighters: self.count("fighters")?,
            n_events: self.count("events")?,
            n_fights: self.count("fights")?,
            n_round_stats: self.count("round_stats")?,
            earliest_event: self
                .scalar("SELECT MIN(date) FROM events WHERE date IS NOT NULL AND date <> ''")?,
            latest_event: self
                .scalar("SELECT MAX(date) FROM events WHERE date IS NOT NULL AND date <> ''")?,
        })
    }

    /// Runs an arbitrary read-only scalar query, e.g. for integrity checks.
    pub fn scalar<T: rusqlite::types::FromSql>(&self, sql: &str) -> Result<T> {
        Ok(self.conn.query_row(sql, [], |row| row.get(0))?)
    }

    // ------------------------------------------------------------------ //
    // Helpers
    // ------------------------------------------------------------------ //

    fn count(&self, table: &'static str) -> Result<i64> {
        self.scalar(&format!("SELECT COUNT(*) FROM {table}"))
    }

    fn query_all<T, P, F>(&self, sql: &str, params: P, map: F) -> Result<Vec<T>>
    where
        P: Params,
        F: FnMut(&Row<'_>) -> rusqlite::Result<T>,
    {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params, map)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    fn query_optional<T, P, F>(&self, sql: &str, params: P, map: F) -> Result<Option<T>>
    where
        P: Params,
        F: FnOnce(&Row<'_>) -> rusqlite::Result<T>,
    {
        let mut stmt = self.conn.prepare(sql)?;
        Ok(stmt.query_row(params, map).optional()?)
    }
}
