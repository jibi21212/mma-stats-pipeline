//! Label-eligible bouts: fights with a real winner, cleaned and ordered.

use chrono::NaiveDate;
use mma_data::{Fight, chronological_key};

use crate::date::parse_iso_date;
use crate::division::{Division, normalize_weight_class};
use crate::method::WinMethod;

/// Method substrings that mean "no real winner". The scraper fills
/// `winner_name` even for draws and no-contests (in card order), so these
/// fights must be excluded from the labels.
const NO_WINNER_MARKERS: [&str; 4] = ["draw", "nc", "no contest", "overturn"];

/// A decisive fight, ready for the career walk.
#[derive(Debug, Clone, PartialEq)]
pub struct Bout {
    /// The fight's primary key.
    pub fight_id: i64,
    /// When it happened.
    pub date: NaiveDate,
    /// Winner's name.
    pub winner: String,
    /// Loser's name.
    pub loser: String,
    /// The raw weight-class string, kept for display.
    pub weight_class: Option<String>,
    /// The normalised division, when resolvable.
    pub division: Option<Division>,
    /// Whether it was a title fight.
    pub title_bout: bool,
    /// How it ended, when the method is a clean finish or decision.
    pub method: Option<WinMethod>,
}

impl Bout {
    /// Converts a stored fight into a bout, or `None` when it has no usable
    /// result: unparseable date, missing or identical names, a missing or blank
    /// method (upcoming or unresolved), or a method marking a draw, no-contest,
    /// overturn or the catch-all `"Other"`.
    pub fn from_fight(fight: &Fight) -> Option<Self> {
        let date = parse_iso_date(fight.date.as_deref()?)?;
        let winner = non_blank(fight.winner_name.as_deref())?;
        let loser = non_blank(fight.loser_name.as_deref())?;
        let method = non_blank(fight.method.as_deref())?;
        if winner == loser || has_no_winner(method) {
            return None;
        }
        Some(Self {
            fight_id: fight.fight_id,
            date,
            winner: winner.to_string(),
            loser: loser.to_string(),
            weight_class: fight.weight_class.clone(),
            division: fight
                .weight_class
                .as_deref()
                .and_then(normalize_weight_class),
            title_bout: fight.title_bout == 1,
            method: WinMethod::classify(method),
        })
    }
}

/// Every label-eligible bout, oldest first (see [`chronological_key`]).
pub fn labelled_bouts(fights: &[Fight]) -> Vec<Bout> {
    let mut bouts: Vec<Bout> = fights.iter().filter_map(Bout::from_fight).collect();
    bouts.sort_by_key(|b| chronological_key(b.date, b.fight_id));
    bouts
}

/// Keeps the text exactly as stored (names are join keys), rejecting blanks.
fn non_blank(text: Option<&str>) -> Option<&str> {
    text.filter(|t| !t.trim().is_empty())
}

/// Whether a method string marks a fight without a decisive winner.
///
/// `"Other"` is the scraper's catch-all; in this data it covers time-limit
/// draws from the 1995 superfights, which carry a made-up winner.
fn has_no_winner(method: &str) -> bool {
    let m = method.trim().to_lowercase();
    m == "other" || NO_WINNER_MARKERS.iter().any(|marker| m.contains(marker))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fight(id: i64, date: &str, w: &str, l: &str, method: &str) -> Fight {
        Fight {
            fight_id: id,
            event_id: None,
            event_name: None,
            date: Some(date.into()),
            winner_name: Some(w.into()),
            loser_name: Some(l.into()),
            weight_class: Some("Lightweight Bout".into()),
            title_bout: 0,
            method: Some(method.into()),
            round_ended: 3,
            time_ended: 300,
            referee: None,
        }
    }

    #[test]
    fn drops_fights_without_a_decisive_result() {
        let fights = [
            fight(1, "2020-01-01", "A", "B", "Decision - Unanimous"),
            fight(2, "2020-01-01", "A", "B", "Draw"),
            fight(3, "2020-01-01", "A", "B", "NC"),
            fight(4, "2020-01-01", "A", "B", "Overturned"),
            fight(5, "2020-01-01", "A", "B", "Other"),
            fight(6, "2020-01-01", "A", "A", "KO/TKO"),
            fight(7, "not a date", "A", "B", "KO/TKO"),
            fight(8, "2020-01-01", "A", "  ", "KO/TKO"),
            fight(9, "2020-01-01", "A", "B", "  "),
            Fight {
                method: None,
                ..fight(10, "2020-01-01", "A", "B", "")
            },
        ];
        let ids: Vec<_> = labelled_bouts(&fights).iter().map(|b| b.fight_id).collect();
        assert_eq!(ids, [1]);
    }

    #[test]
    fn orders_by_date_then_card_order_reversed() {
        let fights = [
            fight(3, "2021-01-01", "A", "B", "KO/TKO"),
            fight(2, "2020-01-01", "C", "D", "KO/TKO"),
            fight(1, "2021-01-01", "E", "F", "KO/TKO"),
        ];
        let ids: Vec<_> = labelled_bouts(&fights).iter().map(|b| b.fight_id).collect();
        assert_eq!(ids, [2, 3, 1]);
    }

    #[test]
    fn keeps_display_fields_and_normalises_the_division() {
        let bout = Bout::from_fight(&fight(9, "2022-05-05", "A", "B", "Submission")).unwrap();
        assert_eq!(bout.method, Some(WinMethod::Submission));
        assert_eq!(bout.division.unwrap().name(), "Lightweight");
        assert_eq!(bout.weight_class.as_deref(), Some("Lightweight Bout"));
    }
}
