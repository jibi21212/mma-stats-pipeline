//! Read-only access to the UFC stats SQLite database (`data/ufc.db`).
//!
//! The Go scraper (`scraper-go/`) is the **only** writer of the database; every
//! Rust component opens it read-only through [`Database`]. The row types in
//! [`schema`] mirror the tables documented in `docs/SCHEMA_CONTRACT.md`:
//!
//! * nullable columns are `Option<T>`;
//! * percentages are `0..=1` fractions, heights and reach are inches, weights
//!   are pounds and durations are seconds;
//! * dates are ISO `YYYY-MM-DD` text, kept as strings here so that a malformed
//!   value never prevents a row from loading. Callers parse them where needed.

mod card;
mod database;
mod error;
mod integrity;
mod paths;
mod rows;
pub mod schema;

#[cfg(feature = "test-support")]
pub mod fixtures;

pub use card::parse_card_number;
pub use database::Database;
pub use error::{DataError, Result};
pub use integrity::{Check, Coverage, IntegrityReport};
pub use paths::DataPaths;
pub use schema::{
    DbSummary, Event, Fight, Fighter, LatestCard, RadarStats, RoundStat, chronological_key,
};
