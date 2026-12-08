//! The Database screens: events, a card's fights, fighter search and the
//! fighter profile (with its radar overlay).

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use mma_data::{Event, Fight, Fighter, RoundStat};

use super::keys::typing_char;
use super::{App, Screen};
use crate::fuzzy;

/// State for the fuzzy fighter search screen.
#[derive(Debug, Clone, Default)]
pub struct FighterSearchState {
    /// Current search query.
    pub query: String,
    /// Names currently shown (post fuzzy filter), best-match-first.
    pub filtered: Vec<String>,
    /// Index of the highlighted row in `filtered`.
    pub selected: usize,
}

/// Loaded data for the fighter-profile screen (career stats + history).
#[derive(Debug, Clone, Default)]
pub struct FighterProfileState {
    /// The profile currently displayed, if loaded.
    pub profile: Option<Fighter>,
    /// Fight history for the displayed fighter.
    pub fights: Vec<Fight>,
}

/// State for the Events screen (browse path).
#[derive(Debug, Clone, Default)]
pub struct EventsState {
    /// All events, most-recent first.
    pub events: Vec<Event>,
    /// Index of the highlighted event.
    pub selected: usize,
}

/// State for the fights-on-one-event screen.
#[derive(Debug, Clone, Default)]
pub struct EventFightsState {
    /// Event whose card is shown (kept for the header).
    pub event: Option<Event>,
    /// Fights on the event, card order.
    pub fights: Vec<Fight>,
    /// Index of the highlighted fight.
    pub selected: usize,
    /// Round stats for the highlighted fight (preview).
    pub rounds: Vec<RoundStat>,
}

impl FighterSearchState {
    pub fn select_prev(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn select_next(&mut self) {
        if self.selected + 1 < self.filtered.len() {
            self.selected += 1;
        }
    }

    pub fn clamp_selection(&mut self) {
        if self.filtered.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.filtered.len() {
            self.selected = self.filtered.len() - 1;
        }
    }

    pub fn selected_name(&self) -> Option<&str> {
        self.filtered.get(self.selected).map(String::as_str)
    }
}

impl EventsState {
    pub fn select_prev(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn select_next(&mut self) {
        if self.selected + 1 < self.events.len() {
            self.selected += 1;
        }
    }

    pub fn clamp_selection(&mut self) {
        if self.events.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.events.len() {
            self.selected = self.events.len() - 1;
        }
    }

    pub fn selected_event(&self) -> Option<&Event> {
        self.events.get(self.selected)
    }
}

impl EventFightsState {
    pub fn select_prev(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn select_next(&mut self) {
        if self.selected + 1 < self.fights.len() {
            self.selected += 1;
        }
    }

    pub fn clamp_selection(&mut self) {
        if self.fights.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.fights.len() {
            self.selected = self.fights.len() - 1;
        }
    }

    pub fn selected_fight(&self) -> Option<&Fight> {
        self.fights.get(self.selected)
    }

    /// The "primary" fighter on the highlighted fight to open as a profile —
    /// the winner when present, else the loser. Screen agents may add an
    /// A/B toggle later; this gives Enter a sensible default.
    pub fn selected_fighter_name(&self) -> Option<&str> {
        let fr = self.selected_fight()?;
        fr.winner_name
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(fr.loser_name.as_deref().filter(|s| !s.is_empty()))
    }
}

impl App {
    /// Every fighter name in the database, for the Find-a-fighter search.
    pub(super) fn fighter_name_pool(&self) -> Vec<String> {
        self.db()
            .and_then(|db| db.fighters())
            .map(|fs| fs.into_iter().map(|f| f.name).collect())
            .unwrap_or_default()
    }

    pub(super) fn on_key_events(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Up => self.events.select_prev(),
            KeyCode::Down => self.events.select_next(),
            KeyCode::Enter => {
                if let Some(ev) = self.events.selected_event() {
                    let id = ev.event_id;
                    self.push(Screen::EventFights { event_id: id });
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn reload_events(&mut self) {
        match self.db().and_then(|db| db.events()) {
            Ok(evs) => self.events.events = evs,
            Err(e) => {
                self.events.events.clear();
                self.status_line = Some(format!("Events load failed: {e}"));
            }
        }
        self.events.clamp_selection();
    }

    pub(super) fn on_key_event_fights(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Up => {
                self.event_fights.select_prev();
                self.load_selected_fight_rounds();
            }
            KeyCode::Down => {
                self.event_fights.select_next();
                self.load_selected_fight_rounds();
            }
            KeyCode::Enter => {
                // Open the highlighted fight's winner as a fighter profile; the
                // screen agent may refine which side to open.
                if let Some(name) = self.event_fights.selected_fighter_name() {
                    let name = name.to_string();
                    self.push(Screen::Fighter { name });
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn load_event_fights(&mut self, event_id: i64) {
        self.event_fights.event = self
            .events
            .events
            .iter()
            .find(|e| e.event_id == event_id)
            .cloned();
        match self.db().and_then(|db| db.fights_for_event(event_id)) {
            Ok(fs) => self.event_fights.fights = fs,
            Err(e) => {
                self.event_fights.fights.clear();
                self.status_line = Some(format!("Card load failed: {e}"));
            }
        }
        self.event_fights.selected = 0;
        self.event_fights.clamp_selection();
        self.load_selected_fight_rounds();
    }

    pub(super) fn load_selected_fight_rounds(&mut self) {
        let Some(fr) = self.event_fights.fights.get(self.event_fights.selected) else {
            self.event_fights.rounds.clear();
            return;
        };
        match self.db().and_then(|db| db.rounds_for_fight(fr.fight_id)) {
            Ok(rs) => self.event_fights.rounds = rs,
            Err(_) => self.event_fights.rounds.clear(),
        }
    }

    pub(super) fn on_key_search(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Up => self.search.select_prev(),
            KeyCode::Down => self.search.select_next(),
            KeyCode::Enter => {
                if let Some(name) = self.search.selected_name() {
                    let name = name.to_string();
                    self.push(Screen::Fighter { name });
                }
            }
            KeyCode::Backspace => {
                self.search.query.pop();
                self.reload_search_list();
            }
            _ => {
                if let Some(c) = typing_char(key) {
                    self.search.query.push(c);
                    self.reload_search_list();
                }
            }
        }
        Ok(())
    }

    /// Recompute the live fuzzy-filtered name list from the query.
    pub(super) fn reload_search_list(&mut self) {
        let names = self.fighter_name_pool();
        self.search.filtered = fuzzy::rank(&names, &self.search.query);
        self.search.clamp_selection();
    }

    pub(super) fn load_fighter_profile(&mut self, name: &str) {
        match self.db().and_then(|db| db.fighter(name)) {
            Ok(p) => self.fighter.profile = p,
            Err(e) => {
                self.fighter.profile = None;
                self.status_line = Some(format!("Profile load failed: {e}"));
            }
        }
        match self.db().and_then(|db| db.fights_for_fighter(name)) {
            Ok(fs) => self.fighter.fights = fs,
            Err(e) => {
                self.fighter.fights.clear();
                self.status_line = Some(format!("Fight history failed: {e}"));
            }
        }
    }

    pub(super) fn radar_subject_names(&self) -> Vec<String> {
        match self.current() {
            Screen::Predict => [self.predict.name_a.clone(), self.predict.name_b.clone()]
                .into_iter()
                .flatten()
                .collect(),
            Screen::Fighter { name } => vec![name.clone()],
            Screen::FighterSearch => self
                .search
                .selected_name()
                .map(|n| vec![n.to_string()])
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    pub(super) fn open_radar(&mut self) {
        let names = self.radar_subject_names();
        if names.is_empty() {
            self.status_line = Some("Pick a fighter first.".to_string());
            return;
        }
        match self.db().and_then(|db| db.radar_stats()) {
            Ok(roster) => match crate::radar::build_overlay_from_stats(&names, &roster) {
                Some(o) => self.radar = Some(o),
                None => {
                    self.status_line = Some("No radar stats for that fighter.".to_string());
                }
            },
            Err(e) => self.status_line = Some(format!("Radar load failed: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn search_selection_bounds() {
        let mut s = FighterSearchState {
            filtered: names(&["a", "b", "c"]),
            ..Default::default()
        };
        s.select_prev();
        assert_eq!(s.selected, 0);
        s.select_next();
        s.select_next();
        s.select_next(); // clamp
        assert_eq!(s.selected, 2);
        assert_eq!(s.selected_name(), Some("c"));
        s.filtered = names(&["a"]);
        s.clamp_selection();
        assert_eq!(s.selected, 0);
    }

    #[test]
    fn events_selection_bounds() {
        let mut e = EventsState {
            events: vec![
                Event {
                    event_id: 1,
                    title: "UFC 1".into(),
                    date: None,
                    location: None,
                },
                Event {
                    event_id: 2,
                    title: "UFC 2".into(),
                    date: None,
                    location: None,
                },
            ],
            ..EventsState::default()
        };
        e.select_next();
        e.select_next();
        assert_eq!(e.selected, 1);
        assert_eq!(e.selected_event().map(|x| x.event_id), Some(2));
    }

    #[test]
    fn event_fights_default_opens_winner_then_loser() {
        let mut ef = EventFightsState {
            fights: vec![Fight {
                fight_id: 7,
                event_id: Some(1),
                event_name: None,
                date: None,
                winner_name: Some("Winner".into()),
                loser_name: Some("Loser".into()),
                weight_class: None,
                title_bout: 0,
                method: None,
                round_ended: 1,
                time_ended: 0,
                referee: None,
            }],
            ..Default::default()
        };
        assert_eq!(ef.selected_fighter_name(), Some("Winner"));
        // Empty winner falls back to loser.
        ef.fights[0].winner_name = Some(String::new());
        assert_eq!(ef.selected_fighter_name(), Some("Loser"));
    }
}
