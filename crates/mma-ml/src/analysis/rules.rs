//! Association rules between binned style features ("fighters with high
//! takedown averages tend to have high control time").
//!
//! Each feature is cut into tertiles (low / med / high), every fighter
//! becomes a transaction of `feature=level` items, frequent itemsets are found
//! with Apriori, and rules are kept when they clear support, confidence and
//! lift floors.

use std::collections::HashMap;
use std::fmt;

use super::style::{N_STYLE, STYLE_FEATURES, StyleMatrix};
use crate::stats;

/// Rule-mining thresholds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuleThresholds {
    /// An itemset must cover at least this share of fighters.
    pub min_support: f64,
    /// `P(consequent | antecedent)` floor.
    pub min_confidence: f64,
    /// Keep only rules this much better than chance.
    pub min_lift: f64,
    /// Below this many fighters rule mining is unreliable and is skipped.
    pub min_fighters: usize,
    /// Largest itemset considered (antecedent plus consequent).
    pub max_itemset: usize,
    /// Keep only the strongest rules, by lift.
    pub max_rules: usize,
}

impl Default for RuleThresholds {
    fn default() -> Self {
        Self {
            min_support: 0.10,
            min_confidence: 0.70,
            min_lift: 1.25,
            min_fighters: 20,
            max_itemset: 3,
            max_rules: 500,
        }
    }
}

/// A tertile bin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Level {
    /// Bottom bin.
    Low,
    /// Middle bin (absent when tied values merge the tertiles into two).
    Med,
    /// Top bin.
    High,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Med => "med",
            Self::High => "high",
        }
    }
}

/// One `feature=level` item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Item {
    /// Index into [`STYLE_FEATURES`].
    pub feature: usize,
    /// The bin.
    pub level: Level,
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}={}",
            STYLE_FEATURES[self.feature].name,
            self.level.name()
        )
    }
}

/// `antecedent => consequent` with its strength measures.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// The "if" items.
    pub antecedent: Vec<Item>,
    /// The "then" items.
    pub consequent: Vec<Item>,
    /// Share of fighters with every item of the rule.
    pub support: f64,
    /// `support / support(antecedent)`.
    pub confidence: f64,
    /// `confidence / support(consequent)`; `1` means independence.
    pub lift: f64,
    /// `support - support(antecedent) * support(consequent)`.
    pub leverage: f64,
    /// `(1 - support(consequent)) / (1 - confidence)`; infinite for rules
    /// that never fail.
    pub conviction: f64,
}

/// Renders items as a sorted, comma-separated list.
pub fn render_items(items: &[Item]) -> String {
    let mut names: Vec<String> = items.iter().map(Item::to_string).collect();
    names.sort();
    names.join(", ")
}

/// Mines rules from the matrix, strongest lift first. Returns nothing when
/// there are fewer fighters than `thresholds.min_fighters`.
pub fn mine_rules(matrix: &StyleMatrix, thresholds: &RuleThresholds) -> Vec<Rule> {
    if matrix.len() < thresholds.min_fighters {
        return Vec::new();
    }
    let transactions = Transactions::from_matrix(matrix);
    let frequent = transactions.frequent_itemsets(thresholds);
    let mut rules: Vec<Rule> = frequent
        .iter()
        .filter(|(itemset, _)| itemset.len() >= 2)
        .flat_map(|(itemset, &support)| rules_from(itemset, support, &frequent, &transactions))
        .filter(|r| r.confidence >= thresholds.min_confidence && r.lift >= thresholds.min_lift)
        .collect();
    rules.sort_by(|a, b| {
        b.lift
            .total_cmp(&a.lift)
            .then(b.confidence.total_cmp(&a.confidence))
            .then(b.support.total_cmp(&a.support))
            .then_with(|| render_items(&a.antecedent).cmp(&render_items(&b.antecedent)))
            .then_with(|| render_items(&a.consequent).cmp(&render_items(&b.consequent)))
    });
    rules.truncate(thresholds.max_rules);
    rules
}

/// Bins `values` into tertiles: `(-inf, q1]`, `(q1, q2]`, `(q2, inf)`, with
/// `q1`, `q2` the 1/3 and 2/3 quantiles (linear interpolation). When ties make
/// a cut point coincide with a neighbour, those bins merge, leaving `low` /
/// `high` for two bins. When both cut points tie with an extreme, the two bins
/// are the minimum against the rest, or the rest against the maximum if the
/// maximum covers both. Only a constant feature has no bins (`None`).
pub fn tertiles(values: &[f64]) -> Option<Vec<Level>> {
    let sorted = stats::sorted(values);
    let quantile = |q| stats::quantile_sorted(&sorted, q).expect("non-empty");
    let (min, q1, q2, max) = (
        quantile(0.0),
        quantile(1.0 / 3.0),
        quantile(2.0 / 3.0),
        quantile(1.0),
    );
    if min == max {
        return None;
    }
    // Interior cut points; each bin is closed on the right.
    let mut cuts = vec![q1, q2];
    cuts.dedup();
    cuts.retain(|&c| c != min && c != max);
    if cuts.is_empty() {
        cuts.push(if q1 == max {
            *sorted.iter().rfind(|&&v| v < max).expect("not constant")
        } else {
            min
        });
    }
    let levels: &[Level] = match cuts.len() {
        2 => &[Level::Low, Level::Med, Level::High],
        _ => &[Level::Low, Level::High],
    };
    Some(
        values
            .iter()
            .map(|v| levels[cuts.iter().filter(|&&c| *v > c).count()])
            .collect(),
    )
}

/// Each item with the set of fighters holding it, as a bitset.
struct Transactions {
    items: Vec<Item>,
    holders: Vec<Vec<u64>>,
    fighters: usize,
}

impl Transactions {
    fn from_matrix(matrix: &StyleMatrix) -> Self {
        let fighters = matrix.len();
        let words = fighters.div_ceil(64);
        let mut items = Vec::new();
        let mut holders = Vec::new();
        for feature in 0..N_STYLE {
            let Some(levels) = tertiles(&matrix.column(feature)) else {
                continue;
            };
            let mut by_level: Vec<(Level, Vec<u64>)> = Vec::new();
            for (row, level) in levels.into_iter().enumerate() {
                let slot = match by_level.iter().position(|(l, _)| *l == level) {
                    Some(i) => i,
                    None => {
                        by_level.push((level, vec![0; words]));
                        by_level.len() - 1
                    }
                };
                by_level[slot].1[row / 64] |= 1 << (row % 64);
            }
            by_level.sort_by_key(|(level, _)| *level);
            for (level, bits) in by_level {
                items.push(Item { feature, level });
                holders.push(bits);
            }
        }
        Self {
            items,
            holders,
            fighters,
        }
    }

    /// Share of fighters holding every item in `itemset` (item indices).
    fn support(&self, itemset: &[usize]) -> f64 {
        let words = self.holders.first().map_or(0, Vec::len);
        let count: u32 = (0..words)
            .map(|w| {
                itemset
                    .iter()
                    .fold(u64::MAX, |acc, &i| acc & self.holders[i][w])
                    .count_ones()
            })
            .sum();
        f64::from(count) / self.fighters as f64
    }

    /// Apriori: grow itemsets one item at a time, keeping only those whose
    /// support clears the floor and whose every subset was frequent.
    fn frequent_itemsets(&self, thresholds: &RuleThresholds) -> HashMap<Vec<usize>, f64> {
        let mut frequent = HashMap::new();
        let mut level: Vec<Vec<usize>> = (0..self.items.len())
            .map(|i| vec![i])
            .filter(|set| self.keep(set, thresholds, &mut frequent))
            .collect();
        for _ in 1..thresholds.max_itemset {
            let mut singles: Vec<usize> = frequent
                .keys()
                .filter(|k| k.len() == 1)
                .map(|k| k[0])
                .collect();
            singles.sort_unstable();
            let mut next = Vec::new();
            for set in &level {
                let last = *set.last().expect("non-empty itemset");
                for &item in singles.iter().filter(|&&i| i > last) {
                    if set
                        .iter()
                        .any(|&s| self.items[s].feature == self.items[item].feature)
                    {
                        continue; // one level per feature: such sets never co-occur
                    }
                    let mut candidate = set.clone();
                    candidate.push(item);
                    if all_subsets_frequent(&candidate, &frequent)
                        && self.keep(&candidate, thresholds, &mut frequent)
                    {
                        next.push(candidate);
                    }
                }
            }
            level = next;
        }
        frequent
    }

    fn keep(
        &self,
        set: &[usize],
        thresholds: &RuleThresholds,
        frequent: &mut HashMap<Vec<usize>, f64>,
    ) -> bool {
        let support = self.support(set);
        let keep = support >= thresholds.min_support;
        if keep {
            frequent.insert(set.to_vec(), support);
        }
        keep
    }
}

fn all_subsets_frequent(candidate: &[usize], frequent: &HashMap<Vec<usize>, f64>) -> bool {
    (0..candidate.len()).all(|skip| {
        let subset: Vec<usize> = candidate
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != skip)
            .map(|(_, &v)| v)
            .collect();
        frequent.contains_key(&subset)
    })
}

/// Every split of `itemset` into a non-empty antecedent and consequent.
fn rules_from(
    itemset: &[usize],
    support: f64,
    frequent: &HashMap<Vec<usize>, f64>,
    transactions: &Transactions,
) -> Vec<Rule> {
    let n = itemset.len();
    (1..(1u32 << n) - 1)
        .map(|mask| {
            let (antecedent, consequent): (Vec<usize>, Vec<usize>) = itemset
                .iter()
                .enumerate()
                .fold((vec![], vec![]), |(mut a, mut c), (i, &item)| {
                    if mask & (1 << i) != 0 {
                        a.push(item)
                    } else {
                        c.push(item)
                    }
                    (a, c)
                });
            let support_a = frequent[&antecedent];
            let support_c = frequent[&consequent];
            let confidence = support / support_a;
            let to_items = |ids: &[usize]| ids.iter().map(|&i| transactions.items[i]).collect();
            Rule {
                antecedent: to_items(&antecedent),
                consequent: to_items(&consequent),
                support,
                confidence,
                lift: confidence / support_c,
                leverage: support - support_a * support_c,
                conviction: if confidence >= 1.0 {
                    f64::INFINITY
                } else {
                    (1.0 - support_c) / (1.0 - confidence)
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::style::StyleRow;

    #[test]
    fn tertiles_close_bins_on_the_right() {
        // Quantiles of 1..=6: q1 = 2.667, q2 = 4.333.
        let levels = tertiles(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
        use Level::*;
        assert_eq!(levels, [Low, Low, Med, Med, High, High]);
    }

    #[test]
    fn tied_cut_points_merge_into_two_bins() {
        // Zero-heavy: q0 = q1 = 0 and q2 = 1/3, so the bottom two bins merge
        // and the only cut left is 1/3.
        let levels = tertiles(&[0.0, 0.0, 0.0, 0.0, 1.0, 2.0]).unwrap();
        use Level::*;
        assert_eq!(levels, [Low, Low, Low, Low, High, High]);
        assert_eq!(tertiles(&[3.0; 5]), None);
    }

    #[test]
    fn a_dominant_value_is_binned_against_the_rest() {
        use Level::*;
        // Seven of nine tied at one end: q1 and q2 both equal that end.
        let zero_heavy = tertiles(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 2.0]).unwrap();
        assert_eq!(zero_heavy, [Low, Low, Low, Low, Low, Low, Low, High, High]);
        let top_heavy = tertiles(&[2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 2.0, 1.0, 0.0]).unwrap();
        assert_eq!(
            top_heavy,
            [High, High, High, High, High, High, High, Low, Low]
        );
        // Half and half: q1 is the minimum and q2 the maximum.
        let binary = tertiles(&[0.0, 1.0, 0.0, 1.0]).unwrap();
        assert_eq!(binary, [Low, High, Low, High]);
    }

    /// Feature 0 perfectly predicts feature 1 (same ordering); feature 2 is
    /// unrelated noise. Every other feature is constant (never binned).
    fn linked() -> StyleMatrix {
        let rows: Vec<StyleRow> = (0..30)
            .map(|i| {
                let mut row = [1.0; N_STYLE];
                row[0] = f64::from(i);
                row[1] = f64::from(i) * 2.0 + 5.0;
                row[2] = f64::from((i * 7) % 30);
                row
            })
            .collect();
        StyleMatrix::from_rows((0..30).map(|i| i.to_string()).collect(), rows)
    }

    #[test]
    fn finds_the_planted_rule_with_exact_measures() {
        let rules = mine_rules(&linked(), &RuleThresholds::default());
        let high = rules
            .iter()
            .find(|r| {
                render_items(&r.antecedent) == "slpm=high"
                    && render_items(&r.consequent) == "str_acc=high"
            })
            .expect("slpm=high => str_acc=high");
        // 10 of 30 fighters are high on both; the link never fails.
        assert!((high.support - 1.0 / 3.0).abs() < 1e-12);
        assert_eq!(high.confidence, 1.0);
        assert!((high.lift - 3.0).abs() < 1e-12);
        assert!((high.leverage - (1.0 / 3.0 - 1.0 / 9.0)).abs() < 1e-12);
        assert_eq!(high.conviction, f64::INFINITY);
        assert!(rules.windows(2).all(|w| w[0].lift >= w[1].lift));
    }

    #[test]
    fn small_samples_yield_no_rules() {
        let few = StyleMatrix::from_rows(vec!["a".into()], vec![[1.0; N_STYLE]]);
        assert!(mine_rules(&few, &RuleThresholds::default()).is_empty());
    }
}
