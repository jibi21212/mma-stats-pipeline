//! Row types mirroring the tables in `docs/SCHEMA_CONTRACT.md`.

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};

/// One row of the `fighters` table.
///
/// The career averages (`slpm` .. `sub_avg`) are computed by ufcstats.com over
/// a fighter's *whole* career, so they must never be used as features for a
/// historical fight (they would leak the result).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fighter {
    /// Primary key.
    pub fighter_id: i64,
    /// Unique display name; the join key used by `fights` and `round_stats`.
    pub name: String,
    /// Ring nickname, if any.
    pub nickname: Option<String>,
    /// Nationality (the scraper stores `"Unlisted"` when unknown).
    pub nationality: Option<String>,
    /// Height in inches.
    pub height_in: Option<i64>,
    /// Listed weight in pounds.
    pub weight_lbs: Option<i64>,
    /// Reach in inches.
    pub reach_in: Option<i64>,
    /// Stance, e.g. `"Orthodox"` or `"Southpaw"`.
    pub stance: Option<String>,
    /// ISO `YYYY-MM-DD` date of birth.
    pub date_of_birth: Option<String>,
    /// Professional wins.
    pub wins: i64,
    /// Professional losses.
    pub losses: i64,
    /// Professional draws.
    pub draws: i64,
    /// Professional no-contests.
    pub no_contests: i64,
    /// `1` if the fighter has held a UFC title, else `0`.
    pub was_champion: i64,
    /// Number of title fights won.
    pub championship_bouts_won: i64,
    /// Significant strikes landed per minute.
    pub slpm: Option<f64>,
    /// Significant striking accuracy (`0..=1`).
    pub str_acc: Option<f64>,
    /// Significant strikes absorbed per minute.
    pub sapm: Option<f64>,
    /// Significant strike defence (`0..=1`).
    pub str_def: Option<f64>,
    /// Takedowns landed per 15 minutes.
    pub td_avg: Option<f64>,
    /// Takedown accuracy (`0..=1`).
    pub td_acc: Option<f64>,
    /// Takedown defence (`0..=1`).
    pub td_def: Option<f64>,
    /// Submission attempts per 15 minutes.
    pub sub_avg: Option<f64>,
}

impl Fighter {
    /// Total recorded bouts (`wins + losses + draws + no_contests`).
    pub fn total_bouts(&self) -> i64 {
        self.wins + self.losses + self.draws + self.no_contests
    }
}

/// One row of the `events` table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Primary key.
    pub event_id: i64,
    /// Unique event title, e.g. `"UFC 311: Makhachev vs. Moicano"`.
    pub title: String,
    /// ISO `YYYY-MM-DD` event date.
    pub date: Option<String>,
    /// Venue / city.
    pub location: Option<String>,
}

/// The sort key that puts fights oldest first.
///
/// Ids run backwards within a date: the scraper stores each card in page
/// order, main event or tournament final first, so on one night the higher id
/// was fought earlier.
pub fn chronological_key<D: Ord>(date: D, fight_id: i64) -> (D, Reverse<i64>) {
    (date, Reverse(fight_id))
}

/// One row of the `fights` table.
///
/// For completed fights `winner_name` / `loser_name` hold the result. The
/// scraper also fills them for draws, no-contests and upcoming bouts (in card
/// order), so consumers must check `method` before treating them as a result:
/// a missing or blank `method` means there is no result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fight {
    /// Primary key; increases in scrape order (see [`chronological_key`]).
    pub fight_id: i64,
    /// Owning event.
    pub event_id: Option<i64>,
    /// Denormalised event title.
    pub event_name: Option<String>,
    /// ISO `YYYY-MM-DD` fight date.
    pub date: Option<String>,
    /// Winner (or first-listed fighter when there is no winner).
    pub winner_name: Option<String>,
    /// Loser (or second-listed fighter when there is no winner).
    pub loser_name: Option<String>,
    /// Raw weight-class string, e.g. `"UFC Welterweight Title Bout"`.
    pub weight_class: Option<String>,
    /// `1` for a title bout, else `0`.
    pub title_bout: i64,
    /// Raw method string, e.g. `"KO/TKO"` or `"Decision - Unanimous"`.
    pub method: Option<String>,
    /// Round the fight ended in.
    pub round_ended: i64,
    /// Time into the final round, in seconds.
    pub time_ended: i64,
    /// Referee name.
    pub referee: Option<String>,
}

impl Fight {
    /// Both fighter names, when present and non-blank.
    pub fn fighter_names(&self) -> Option<(&str, &str)> {
        let a = self.winner_name.as_deref().map(str::trim)?;
        let b = self.loser_name.as_deref().map(str::trim)?;
        (!a.is_empty() && !b.is_empty()).then_some((a, b))
    }
}

/// One wide row of `round_stats`: a fighter's totals for one round of a fight.
///
/// Counters are `NOT NULL DEFAULT 0` in the schema; `*_pct` columns are
/// `0..=1` fractions and `control_time` is in seconds. Field names match the
/// column names one to one.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoundStat {
    pub round_stat_id: i64,
    pub fight_id: Option<i64>,
    pub fighter_name: Option<String>,
    /// `"w"`, `"l"` or `"d"`.
    pub result: Option<String>,
    pub round_number: Option<i64>,
    pub knockdowns: i64,
    pub sub_attempts: i64,
    pub reversals: i64,
    pub control_time: i64,
    pub td_landed: i64,
    pub td_attempted: i64,
    pub td_pct: f64,
    pub sig_str_landed: i64,
    pub sig_str_attempted: i64,
    pub sig_str_pct: f64,
    pub total_str_landed: i64,
    pub total_str_attempted: i64,
    pub total_str_pct: f64,
    pub head_landed: i64,
    pub head_attempted: i64,
    pub head_pct: f64,
    pub body_landed: i64,
    pub body_attempted: i64,
    pub body_pct: f64,
    pub leg_landed: i64,
    pub leg_attempted: i64,
    pub leg_pct: f64,
    pub distance_landed: i64,
    pub distance_attempted: i64,
    pub distance_pct: f64,
    pub clinch_landed: i64,
    pub clinch_attempted: i64,
    pub clinch_pct: f64,
    pub ground_landed: i64,
    pub ground_attempted: i64,
    pub ground_pct: f64,
}

/// The newest numbered UFC card, used as the home-screen headline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LatestCard {
    /// The event's primary key.
    pub event_id: i64,
    /// Full event title.
    pub title: String,
    /// ISO `YYYY-MM-DD` event date.
    pub date: Option<String>,
    /// Venue / city.
    pub location: Option<String>,
    /// Parsed card number (e.g. `311`), or `None` when no numbered card exists
    /// and the newest event of any kind was used instead.
    pub number: Option<u32>,
}

/// Database-wide row counts and date span.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DbSummary {
    /// Rows in `fighters`.
    pub n_fighters: i64,
    /// Rows in `events`.
    pub n_events: i64,
    /// Rows in `fights`.
    pub n_fights: i64,
    /// Rows in `round_stats`.
    pub n_round_stats: i64,
    /// Earliest event date (ISO), if any event has one.
    pub earliest_event: Option<String>,
    /// Latest event date (ISO), if any event has one.
    pub latest_event: Option<String>,
}

/// The six "higher is better" career averages drawn on the radar overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RadarStats {
    /// Fighter name.
    pub name: String,
    /// `[slpm, str_acc, str_def, td_avg, td_def, sub_avg]`, in that order.
    pub axes: [Option<f64>; 6],
}
