//! The Model screen's actions: training runs as a background job.

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};

use super::{App, NO_DATABASE};
use crate::jobs;

impl App {
    pub(super) fn on_key_model(&mut self, key: KeyEvent) -> Result<()> {
        if key.code == KeyCode::Enter {
            self.start_train();
        }
        Ok(())
    }

    /// Launch training as a background job + show the loading overlay.
    pub fn start_train(&mut self) {
        if self.job.is_some() {
            return;
        }
        if self.db.is_none() {
            self.status_line = Some(format!("{NO_DATABASE}."));
            return;
        }
        let mut job =
            jobs::spawn_train(self.config.db_path.clone(), self.config.model_path.clone());
        job.push_log("$ training model...".to_string());
        self.job = Some(job);
        self.status_line = Some("Training model (this can take a while)...".to_string());
    }
}
