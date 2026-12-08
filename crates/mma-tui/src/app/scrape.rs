//! The Scrape screen: run options and launching the scraper job.

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};

use super::App;
use crate::jobs;
use crate::scraper::ScrapeOptions;

/// State for the Scrape screen options (chips that update instantly).
#[derive(Debug, Clone, Default)]
pub struct ScrapeState {
    /// `--full` toggle for the next run.
    pub full: bool,
    /// `--limit` value for the next run (None = no limit).
    pub limit: Option<u32>,
    /// `--rate` value for the next run (None = scraper default).
    pub rate: Option<f64>,
}

impl ScrapeState {
    /// Adjust the `--limit` value by `delta`; clamps to >= 0 and clears at 0.
    pub fn bump_limit(&mut self, delta: i64) {
        let current = self.limit.unwrap_or(0) as i64;
        let next = (current + delta).max(0);
        self.limit = if next == 0 { None } else { Some(next as u32) };
    }

    /// Adjust the `--rate` value by `delta`; clamps to > 0 and clears at <= 0.
    pub fn bump_rate(&mut self, delta: f64) {
        let next = self.rate.unwrap_or(0.0) + delta;
        self.rate = if next > 0.0 {
            Some((next * 100.0).round() / 100.0)
        } else {
            None
        };
    }
}

impl App {
    pub(super) fn on_key_scrape(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Char('+') | KeyCode::Char('=') => self.scrape.bump_limit(50),
            KeyCode::Char('-') | KeyCode::Char('_') => self.scrape.bump_limit(-50),
            KeyCode::Char('[') => self.scrape.bump_rate(-0.5),
            KeyCode::Char(']') => self.scrape.bump_rate(0.5),
            KeyCode::Enter => self.start_scrape(),
            _ => {}
        }
        Ok(())
    }

    /// Launch the scraper as a background job + show the loading overlay.
    pub fn start_scrape(&mut self) {
        if self.job.is_some() {
            return;
        }
        let opts = ScrapeOptions {
            full: self.scrape.full,
            limit: self.scrape.limit,
            rate: self.scrape.rate,
        };
        self.refresh_scrape_traces_status();
        let mut job = jobs::spawn_scrape(&self.config, &opts);
        job.push_log("$ starting scraper...".to_string());
        self.job = Some(job);
        self.status_line = Some("Scraping...".to_string());
    }

    /// Probe local Jaeger and cache the one-line traces status for the Scrape UI.
    pub(super) fn refresh_scrape_traces_status(&mut self) {
        self.scrape_traces_status =
            crate::otel::ChildOtel::for_scraper(&self.config.repo_root).status_line;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrape_limit_and_rate_bumps() {
        let mut s = ScrapeState::default();
        s.bump_limit(50);
        s.bump_limit(50);
        assert_eq!(s.limit, Some(100));
        s.bump_limit(-200);
        assert_eq!(s.limit, None);

        s.bump_rate(1.0);
        s.bump_rate(0.5);
        assert_eq!(s.rate, Some(1.5));
        s.bump_rate(-5.0);
        assert_eq!(s.rate, None);
    }
}
