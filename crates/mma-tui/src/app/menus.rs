//! The Home and Database hub menus.

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};

use super::{App, DATABASE_MENU, HOME_MENU, Screen};

impl App {
    pub(super) fn on_key_home(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Up => {
                self.home_selected = self.home_selected.saturating_sub(1);
            }
            KeyCode::Down => {
                if self.home_selected + 1 < HOME_MENU.len() {
                    self.home_selected += 1;
                }
            }
            KeyCode::Enter => {
                let target = match self.home_selected {
                    0 => Screen::Scrape,
                    1 => Screen::Database,
                    2 => Screen::Predict,
                    _ => Screen::Model,
                };
                self.push(target);
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn on_key_database(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Up => {
                self.database_selected = self.database_selected.saturating_sub(1);
            }
            KeyCode::Down => {
                if self.database_selected + 1 < DATABASE_MENU.len() {
                    self.database_selected += 1;
                }
            }
            KeyCode::Enter => {
                let target = if self.database_selected == 0 {
                    Screen::Events
                } else {
                    Screen::FighterSearch
                };
                self.push(target);
            }
            _ => {}
        }
        Ok(())
    }
}
