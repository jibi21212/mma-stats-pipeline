//! Latency summaries from the scraper's JSONL span dumps (one OpenTelemetry
//! span per line, written by scraper-go/internal/telemetry).

use std::collections::BTreeMap;

use serde::Deserialize;

/// One recorded span (only the fields the summaries need).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Span {
    /// Span name, e.g. `etl.extract` or `scraper.run`.
    pub name: String,
    /// Duration in nanoseconds.
    pub duration_ns: u64,
    /// `UNSET`, `OK` or `ERROR`.
    #[serde(default)]
    pub status_code: String,
    /// The trace the span belongs to.
    #[serde(default)]
    pub trace_id: String,
    /// String-valued attributes such as `etl.stage` and `etl.unit`.
    #[serde(default)]
    pub attrs: BTreeMap<String, serde_json::Value>,
}

impl Span {
    fn attr(&self, key: &str) -> Option<String> {
        self.attrs.get(key).map(|v| match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        })
    }

    fn attr_count(&self, key: &str) -> u64 {
        self.attrs
            .get(key)
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
    }
}

/// How spans are grouped into rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grouping {
    /// By span name.
    Name,
    /// By `etl.stage` (extract / transform / load), else span name.
    Stage,
    /// By `etl.stage/etl.unit`, else span name.
    StageUnit,
}

impl Grouping {
    fn key(self, span: &Span) -> String {
        match self {
            Self::Name => span.name.clone(),
            Self::Stage => span.attr("etl.stage").unwrap_or_else(|| span.name.clone()),
            Self::StageUnit => match span.attr("etl.stage") {
                Some(stage) => format!(
                    "{stage}/{}",
                    span.attr("etl.unit").as_deref().unwrap_or("?")
                ),
                None => span.name.clone(),
            },
        }
    }
}

/// One group's duration statistics, in nanoseconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub key: String,
    pub count: usize,
    pub errors: usize,
    pub p50_ns: u64,
    pub p95_ns: u64,
    pub min_ns: u64,
    pub max_ns: u64,
}

/// Parses JSONL text into spans, returning the spans and a warning for each
/// line that is not a span (a malformed line never stops the summary).
pub fn parse_spans(source: &str, text: &str) -> (Vec<Span>, Vec<String>) {
    let mut spans = Vec::new();
    let mut warnings = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<Span>(line) {
            Ok(span) => spans.push(span),
            Err(e) => warnings.push(format!("skip {source}:{}: {e}", number + 1)),
        }
    }
    (spans, warnings)
}

/// One row per group, sorted by key.
pub fn summarize(spans: &[Span], grouping: Grouping) -> Vec<Row> {
    let mut groups: BTreeMap<String, (Vec<u64>, usize)> = BTreeMap::new();
    for span in spans {
        let entry = groups.entry(grouping.key(span)).or_default();
        entry.0.push(span.duration_ns);
        if span.status_code == "ERROR" {
            entry.1 += 1;
        }
    }
    groups
        .into_iter()
        .map(|(key, (mut durations, errors))| {
            durations.sort_unstable();
            Row {
                key,
                count: durations.len(),
                errors,
                p50_ns: percentile_ns(&durations, 50.0),
                p95_ns: percentile_ns(&durations, 95.0),
                min_ns: durations[0],
                max_ns: durations[durations.len() - 1],
            }
        })
        .collect()
}

/// The `p`th percentile of sorted durations by linear interpolation between
/// closest ranks (NumPy's default), rounded to the nearest nanosecond.
pub fn percentile_ns(sorted: &[u64], p: f64) -> u64 {
    match sorted {
        [] => 0,
        [only] => *only,
        _ => {
            let rank = (sorted.len() - 1) as f64 * p / 100.0;
            let (lo, hi) = (rank.floor() as usize, rank.ceil() as usize);
            let fraction = rank - lo as f64;
            (sorted[lo] as f64 * (1.0 - fraction) + sorted[hi] as f64 * fraction).round() as u64
        }
    }
}

/// Rows loaded per kind, from `etl.load` span attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LoadCounts {
    pub fighters: u64,
    pub events: u64,
    pub fights: u64,
    pub round_stats: u64,
}

impl LoadCounts {
    /// Every row loaded.
    pub fn total(&self) -> u64 {
        self.fighters + self.events + self.fights + self.round_stats
    }
}

/// Counts what the `etl.load` spans stored.
pub fn load_counts(spans: &[Span]) -> LoadCounts {
    let mut counts = LoadCounts::default();
    for span in spans.iter().filter(|s| s.name == "etl.load") {
        match span.attr("etl.unit").as_deref() {
            Some("fighter") => counts.fighters += 1,
            Some("event") => {
                counts.events += 1;
                counts.fights += span.attr_count("etl.fight_count");
                counts.round_stats += span.attr_count("etl.round_count");
            }
            _ => {}
        }
    }
    counts
}

/// The longest span called `name` (a file may hold several runs).
pub fn longest<'a>(spans: &'a [Span], name: &str) -> Option<&'a Span> {
    spans
        .iter()
        .filter(|s| s.name == name)
        .max_by_key(|s| s.duration_ns)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = r#"
{"name":"etl.extract","duration_ns":100,"status_code":"UNSET","attrs":{"etl.stage":"extract","etl.unit":"fighter"}}
{"name":"etl.extract","duration_ns":300,"status_code":"ERROR","attrs":{"etl.stage":"extract","etl.unit":"fighter"}}
{"name":"etl.load","duration_ns":50,"attrs":{"etl.stage":"load","etl.unit":"event","etl.fight_count":12,"etl.round_count":60}}
{"name":"etl.load","duration_ns":20,"attrs":{"etl.stage":"load","etl.unit":"fighter"}}
not json
{"name":"scraper.run","duration_ns":2000000000,"trace_id":"abc"}
"#;

    #[test]
    fn malformed_lines_are_skipped_with_a_warning() {
        let (spans, warnings) = parse_spans("dump.jsonl", DUMP);
        assert_eq!(spans.len(), 5);
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].starts_with("skip dump.jsonl:6:"),
            "{warnings:?}"
        );
    }

    #[test]
    fn percentiles_interpolate_linearly() {
        // NumPy: percentile([10, 20, 30, 40], 50) = 25; p95 = 38.5 -> 39.
        assert_eq!(percentile_ns(&[10, 20, 30, 40], 50.0), 25);
        assert_eq!(percentile_ns(&[10, 20, 30, 40], 95.0), 39);
        assert_eq!(percentile_ns(&[7], 95.0), 7);
        assert_eq!(percentile_ns(&[], 50.0), 0);
    }

    #[test]
    fn groupings_count_durations_and_errors() {
        let (spans, _) = parse_spans("d", DUMP);
        let by_unit = summarize(&spans, Grouping::StageUnit);
        let extract = by_unit.iter().find(|r| r.key == "extract/fighter").unwrap();
        assert_eq!((extract.count, extract.errors), (2, 1));
        assert_eq!(
            (extract.min_ns, extract.p50_ns, extract.max_ns),
            (100, 200, 300)
        );
        let by_stage = summarize(&spans, Grouping::Stage);
        assert!(
            by_stage.iter().any(|r| r.key == "scraper.run"),
            "no stage falls back to the name"
        );
    }

    #[test]
    fn load_counts_and_the_run_span() {
        let (spans, _) = parse_spans("d", DUMP);
        let counts = load_counts(&spans);
        assert_eq!(
            counts,
            LoadCounts {
                fighters: 1,
                events: 1,
                fights: 12,
                round_stats: 60
            }
        );
        assert_eq!(counts.total(), 74);
        assert_eq!(longest(&spans, "scraper.run").unwrap().trace_id, "abc");
    }
}
