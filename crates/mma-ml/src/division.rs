//! Weight classes: normalising raw strings onto the men's and women's ladders.
//!
//! The UFC records weight classes as free text (`"UFC Welterweight Title
//! Bout"`, `"Women's Strawweight Bout"`, `"Catch Weight Bout"`). Each string
//! is normalised to a [`Division`]: a gender plus an ordinal rank on that
//! gender's ladder. The two ladders are separate, so ordinals are only
//! comparable within one gender.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Which of the two weight-class ladders a division sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Gender {
    /// The men's ladder (Flyweight .. Heavyweight).
    #[serde(rename = "M")]
    Men,
    /// The women's ladder (Strawweight .. Featherweight).
    #[serde(rename = "W")]
    Women,
}

impl Gender {
    /// Lower-case plural noun used in refusal messages (`"men"` / `"women"`).
    pub fn noun(self) -> &'static str {
        match self {
            Self::Men => "men",
            Self::Women => "women",
        }
    }
}

/// A canonical division: a rank on one gender's ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Division {
    /// The ladder this division belongs to.
    pub gender: Gender,
    /// 1-based rank on that ladder, lightest first.
    pub ordinal: u8,
}

impl Division {
    /// Steps between two divisions on the same ladder, or `None` across ladders.
    pub fn distance(self, other: Self) -> Option<u8> {
        (self.gender == other.gender).then(|| self.ordinal.abs_diff(other.ordinal))
    }

    /// The weight class this division corresponds to.
    pub fn weight_class(self) -> &'static WeightClass {
        WeightClass::ALL
            .iter()
            .find(|wc| wc.division == self)
            .expect("every Division is constructed from the ladder")
    }

    /// Human-readable name, e.g. `"Light Heavyweight"`.
    pub fn name(self) -> &'static str {
        self.weight_class().name
    }
}

impl fmt::Display for Division {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One rung on a weight-class ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WeightClass {
    /// Display name.
    pub name: &'static str,
    /// The canonical division.
    pub division: Division,
}

const fn class(name: &'static str, gender: Gender, ordinal: u8) -> WeightClass {
    WeightClass {
        name,
        division: Division { gender, ordinal },
    }
}

impl WeightClass {
    /// Every weight class: the men's ladder (lightest first), then the women's.
    pub const ALL: [WeightClass; 12] = [
        class("Flyweight", Gender::Men, 1),
        class("Bantamweight", Gender::Men, 2),
        class("Featherweight", Gender::Men, 3),
        class("Lightweight", Gender::Men, 4),
        class("Welterweight", Gender::Men, 5),
        class("Middleweight", Gender::Men, 6),
        class("Light Heavyweight", Gender::Men, 7),
        class("Heavyweight", Gender::Men, 8),
        class("Women's Strawweight", Gender::Women, 1),
        class("Women's Flyweight", Gender::Women, 2),
        class("Women's Bantamweight", Gender::Women, 3),
        class("Women's Featherweight", Gender::Women, 4),
    ];

    fn named(name: &str) -> Division {
        Self::ALL
            .iter()
            .find(|wc| wc.name == name)
            .map(|wc| wc.division)
            .expect("ladder name is defined in WeightClass::ALL")
    }
}

/// Normalises a raw `weight_class` string to a [`Division`].
///
/// Returns `None` for catch weight, open weight, blanks and anything
/// unrecognised. Matching is by lower-case substring, so order matters:
///
/// * `"women"` routes to the women's ladder first;
/// * `"light heavyweight"` is tested before `"heavyweight"` (the former
///   contains the latter), and `"super heavyweight"` maps to Heavyweight.
pub fn normalize_weight_class(raw: &str) -> Option<Division> {
    let s = raw.trim().to_lowercase();
    if s.is_empty()
        || ["catch weight", "catchweight", "open weight", "openweight"]
            .iter()
            .any(|unresolved| s.contains(unresolved))
    {
        return None;
    }

    let rules: &[(&str, &str)] = if s.contains("women") {
        &[
            ("strawweight", "Women's Strawweight"),
            ("flyweight", "Women's Flyweight"),
            ("bantamweight", "Women's Bantamweight"),
            ("featherweight", "Women's Featherweight"),
        ]
    } else {
        &[
            ("light heavyweight", "Light Heavyweight"),
            ("super heavyweight", "Heavyweight"),
            ("flyweight", "Flyweight"),
            ("bantamweight", "Bantamweight"),
            ("featherweight", "Featherweight"),
            ("lightweight", "Lightweight"),
            ("welterweight", "Welterweight"),
            ("middleweight", "Middleweight"),
            ("heavyweight", "Heavyweight"),
        ]
    };
    rules
        .iter()
        .find(|(needle, _)| s.contains(needle))
        .map(|(_, name)| WeightClass::named(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn men(ordinal: u8) -> Option<Division> {
        Some(Division {
            gender: Gender::Men,
            ordinal,
        })
    }

    fn women(ordinal: u8) -> Option<Division> {
        Some(Division {
            gender: Gender::Women,
            ordinal,
        })
    }

    #[test]
    fn normalizes_real_weight_class_strings() {
        let cases = [
            ("Lightweight Bout", men(4)),
            ("UFC Welterweight Title Bout", men(5)),
            ("Light Heavyweight Bout", men(7)),
            ("Heavyweight Bout", men(8)),
            ("Super Heavyweight Bout", men(8)),
            (
                "Ultimate Fighter 9 Welterweight Tournament Title Bout",
                men(5),
            ),
            ("Flyweight Bout", men(1)),
            ("Women's Strawweight Bout", women(1)),
            ("UFC Women's Flyweight Title Bout", women(2)),
            ("Women's Bantamweight Bout", women(3)),
            ("Women's Featherweight Bout", women(4)),
            ("Catch Weight Bout", None),
            ("Open Weight Bout", None),
            ("", None),
            ("   ", None),
            ("Mystery Bout", None),
        ];
        for (raw, expected) in cases {
            assert_eq!(normalize_weight_class(raw), expected, "{raw}");
        }
    }

    #[test]
    fn light_heavyweight_is_not_heavyweight() {
        assert_ne!(
            normalize_weight_class("Light Heavyweight Bout"),
            normalize_weight_class("Heavyweight Bout")
        );
    }

    #[test]
    fn ladders_are_separate() {
        let w_fly = normalize_weight_class("Women's Flyweight").unwrap();
        let m_fly = normalize_weight_class("Flyweight").unwrap();
        assert_eq!(w_fly.distance(m_fly), None);
        assert_eq!(
            m_fly.distance(normalize_weight_class("Lightweight").unwrap()),
            Some(3)
        );
    }

    #[test]
    fn ladder_lists_men_then_women_in_rank_order() {
        let men: Vec<_> = WeightClass::ALL
            .iter()
            .take(8)
            .map(|wc| wc.division.ordinal)
            .collect();
        assert_eq!(men, (1..=8).collect::<Vec<_>>());
        assert!(
            WeightClass::ALL[8..]
                .iter()
                .all(|wc| wc.division.gender == Gender::Women)
        );
        assert_eq!(men.len() + 4, WeightClass::ALL.len());
    }

    #[test]
    fn division_names_round_trip() {
        for wc in WeightClass::ALL {
            assert_eq!(wc.division.name(), wc.name);
            assert_eq!(normalize_weight_class(wc.name), Some(wc.division));
        }
    }
}
