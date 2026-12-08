//! Time-invariant physical attributes read from the `fighters` table.

use chrono::NaiveDate;
use mma_data::Fighter;

use crate::date::parse_iso_date;

/// The only `fighters` columns the predictor reads.
///
/// Career averages (`slpm`, `td_avg`, ...) are deliberately absent: they cover
/// a fighter's whole career, including fights after the one being predicted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Profile {
    /// Reach in inches.
    pub reach_in: Option<f64>,
    /// Height in inches.
    pub height_in: Option<f64>,
    /// Stance as stored, for display.
    pub stance: Option<String>,
    /// Date of birth.
    pub born: Option<NaiveDate>,
}

impl Profile {
    /// Extracts the static attributes from a database row.
    pub fn from_fighter(fighter: &Fighter) -> Self {
        Self {
            reach_in: fighter.reach_in.map(|r| r as f64),
            height_in: fighter.height_in.map(|h| h as f64),
            stance: fighter.stance.clone(),
            born: fighter.date_of_birth.as_deref().and_then(parse_iso_date),
        }
    }

    /// Whether the fighter fights southpaw.
    pub fn is_southpaw(&self) -> bool {
        self.stance
            .as_deref()
            .is_some_and(|s| s.to_lowercase().contains("southpaw"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn southpaw_detection_is_case_insensitive() {
        let mut p = Profile {
            stance: Some("Southpaw".into()),
            ..Profile::default()
        };
        assert!(p.is_southpaw());
        p.stance = Some("orthodox".into());
        assert!(!p.is_southpaw());
        p.stance = None;
        assert!(!p.is_southpaw());
    }
}
