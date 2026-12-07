//! Date parsing shared by the career walk and the predictor.

use chrono::NaiveDate;

/// Days per year used for ages (accounts for leap years on average).
pub const DAYS_PER_YEAR: f64 = 365.25;

/// Parses an ISO `YYYY-MM-DD` date, tolerating surrounding whitespace and a
/// trailing time component (`"2024-01-01 00:00:00"`).
pub fn parse_iso_date(raw: &str) -> Option<NaiveDate> {
    let trimmed = raw.trim();
    let day = trimmed.get(..10).unwrap_or(trimmed);
    NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()
}

/// Whole days from `earlier` to `later` (negative if `later` is earlier).
pub fn days_between(earlier: NaiveDate, later: NaiveDate) -> i64 {
    (later - earlier).num_days()
}

/// Age in fractional years at `on` for someone born on `born`.
pub fn age_years(born: NaiveDate, on: NaiveDate) -> f64 {
    days_between(born, on) as f64 / DAYS_PER_YEAR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iso_dates_and_rejects_garbage() {
        let d = NaiveDate::from_ymd_opt(2024, 3, 2).unwrap();
        assert_eq!(parse_iso_date("2024-03-02"), Some(d));
        assert_eq!(parse_iso_date(" 2024-03-02 "), Some(d));
        assert_eq!(parse_iso_date("2024-03-02 00:00:00"), Some(d));
        assert_eq!(parse_iso_date("March 2, 2024"), None);
        assert_eq!(parse_iso_date(""), None);
        assert_eq!(parse_iso_date("2024-02-30"), None);
    }

    #[test]
    fn ages_use_julian_years() {
        let born = NaiveDate::from_ymd_opt(1990, 1, 1).unwrap();
        let on = NaiveDate::from_ymd_opt(2000, 1, 1).unwrap();
        assert!((age_years(born, on) - 3652.0 / 365.25).abs() < 1e-12);
    }
}
