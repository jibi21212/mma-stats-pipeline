//! Key handling: a pure interpretation layer (global bindings and
//! Ctrl+letter chords) and the dispatch that applies its intent to the app.

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::{App, PredictSlot, Screen};

/// Which screen a key is being interpreted against (Ctrl+letter commands are
/// per-screen; Other covers Home / Database / Events / profiles).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyScreen {
    Predict,
    Scrape,
    Model,
    FighterSearch,
    Fighter,
    Other,
}

impl KeyScreen {
    fn of(screen: &Screen) -> Self {
        match screen {
            Screen::Predict => Self::Predict,
            Screen::Scrape => Self::Scrape,
            Screen::Model => Self::Model,
            Screen::FighterSearch => Self::FighterSearch,
            Screen::Fighter { .. } => Self::Fighter,
            _ => Self::Other,
        }
    }
}

/// Snapshot of the bits `interpret_key` needs. Pure so chord behaviour can be
/// unit-tested without constructing a full `App`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KeyCtx {
    picker_open: bool,
    radar_open: bool,
    /// `None` = no job overlay; `Some(false)` = running; `Some(true)` = finished.
    job_finished: Option<bool>,
    screen: KeyScreen,
}

/// Outcome of one key after global / Ctrl+letter binding rules, before
/// per-screen typing and arrows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyIntent {
    Noop,
    Quit,
    GoHome,
    Pop,
    DismissJob,
    CloseSnapshotPicker,
    CloseRadar,
    OpenRadar,
    ClearMatchup,
    PredictPrime,
    PredictToggleSnapshot,
    PredictUpcomingCard,
    ScrapeToggleFull,
    ScrapeRun,
    ModelTrain,
    ModelReload,
    Forward,
}

fn is_ctrl_backspace(key: &KeyEvent) -> bool {
    if !key.modifiers.contains(KeyModifiers::CONTROL) {
        return false;
    }
    matches!(key.code, KeyCode::Backspace | KeyCode::Char('h' | 'H'))
}

pub(super) fn typing_char(key: KeyEvent) -> Option<char> {
    match key.code {
        KeyCode::Char(c)
            if !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) =>
        {
            Some(c)
        }
        _ => None,
    }
}

fn ctrl_letter(key: &KeyEvent) -> Option<char> {
    if !key.modifiers.contains(KeyModifiers::CONTROL) {
        return None;
    }
    match key.code {
        KeyCode::Char(c) => Some(c.to_ascii_lowercase()),
        _ => None,
    }
}

/// Pure key interpretation: Ctrl+C quits, letter commands are held Ctrl+letter
/// chords so typing never fires them, and printable letters otherwise Forward
/// into the focused search field. Ctrl+Q is never quit.
fn interpret_key(key: &KeyEvent, ctx: &KeyCtx) -> KeyIntent {
    if ctrl_letter(key) == Some('c') {
        return KeyIntent::Quit;
    }

    if ctx.job_finished.is_none() && ctx.screen == KeyScreen::Predict && is_ctrl_backspace(key) {
        return KeyIntent::ClearMatchup;
    }

    if let Some(c) = ctrl_letter(key) {
        return interpret_ctrl_letter(c, ctx);
    }

    if ctx.job_finished.is_some() {
        let finished = ctx.job_finished == Some(true);
        return match key.code {
            KeyCode::Home if finished => KeyIntent::GoHome,
            KeyCode::Esc | KeyCode::Enter if finished => KeyIntent::DismissJob,
            _ => KeyIntent::Noop,
        };
    }

    if ctx.radar_open {
        return match key.code {
            KeyCode::Home => KeyIntent::GoHome,
            KeyCode::Esc => KeyIntent::CloseRadar,
            _ => KeyIntent::Noop,
        };
    }

    match key.code {
        KeyCode::Home => KeyIntent::GoHome,
        KeyCode::Esc => {
            if ctx.picker_open {
                KeyIntent::CloseSnapshotPicker
            } else {
                KeyIntent::Pop
            }
        }
        KeyCode::Backspace
            if !matches!(ctx.screen, KeyScreen::Predict | KeyScreen::FighterSearch) =>
        {
            KeyIntent::Pop
        }
        _ => KeyIntent::Forward,
    }
}

fn interpret_ctrl_letter(c: char, ctx: &KeyCtx) -> KeyIntent {
    if ctx.job_finished.is_some() {
        return KeyIntent::Noop;
    }
    match (c, ctx.screen) {
        ('p', KeyScreen::Predict) => KeyIntent::PredictPrime,
        ('s', KeyScreen::Predict) => KeyIntent::PredictToggleSnapshot,
        ('u', KeyScreen::Predict) => KeyIntent::PredictUpcomingCard,
        ('r', KeyScreen::Predict | KeyScreen::FighterSearch | KeyScreen::Fighter) => {
            KeyIntent::OpenRadar
        }
        ('f', KeyScreen::Scrape) => KeyIntent::ScrapeToggleFull,
        ('r', KeyScreen::Scrape) => KeyIntent::ScrapeRun,
        ('t', KeyScreen::Model) => KeyIntent::ModelTrain,
        ('l', KeyScreen::Model) => KeyIntent::ModelReload,
        _ => KeyIntent::Noop,
    }
}

impl App {
    fn key_ctx(&self) -> KeyCtx {
        KeyCtx {
            picker_open: self.predict.picker_open,
            radar_open: self.radar.is_some(),
            job_finished: self.job.as_ref().map(|j| j.status.is_finished()),
            screen: KeyScreen::of(self.current()),
        }
    }

    /// Handle one key event, mutating state and possibly triggering side
    /// effects. Letter commands are held Ctrl+letter chords so search fields
    /// accept `q` / `s` / `p` / etc. as typed text.
    pub fn on_key(&mut self, key: KeyEvent) -> Result<()> {
        if key.kind != KeyEventKind::Press {
            return Ok(());
        }
        let intent = interpret_key(&key, &self.key_ctx());
        // With no database there is nothing to act on: only navigation applies.
        let navigation = matches!(
            intent,
            KeyIntent::Quit | KeyIntent::GoHome | KeyIntent::Pop | KeyIntent::DismissJob
        );
        if self.awaiting_data() && !navigation {
            return Ok(());
        }
        self.apply_key_intent(key, intent)
    }

    fn apply_key_intent(&mut self, key: KeyEvent, intent: KeyIntent) -> Result<()> {
        match intent {
            KeyIntent::Noop => {}
            KeyIntent::Quit => self.should_quit = true,
            KeyIntent::GoHome => {
                if self.job.as_ref().is_some_and(|j| j.status.is_finished()) {
                    self.job = None;
                }
                self.go_home();
            }
            KeyIntent::Pop => {
                self.pop();
            }
            KeyIntent::DismissJob => self.job = None,
            KeyIntent::CloseSnapshotPicker => self.predict.picker_open = false,
            KeyIntent::CloseRadar => self.radar = None,
            KeyIntent::OpenRadar => {
                if self.radar.is_some() {
                    self.radar = None;
                } else {
                    self.open_radar();
                }
            }
            KeyIntent::ClearMatchup => self.clear_matchup(),
            KeyIntent::PredictPrime => {
                if self.predict.both_selected() {
                    self.toggle_prime_vs_prime();
                }
            }
            KeyIntent::PredictToggleSnapshot => {
                if self.predict.picker_open {
                    self.predict.picker_open = false;
                } else if self.predict.both_selected() {
                    self.open_snapshot_picker(PredictSlot::A);
                }
            }
            KeyIntent::PredictUpcomingCard => self.predict_latest_upcoming_card(),
            KeyIntent::ScrapeToggleFull => self.scrape.full = !self.scrape.full,
            KeyIntent::ScrapeRun => self.start_scrape(),
            KeyIntent::ModelTrain => self.start_train(),
            KeyIntent::ModelReload => {
                self.engine.reload();
                self.status_line = Some("Reloading the model from disk...".to_string());
            }
            KeyIntent::Forward => match self.current().clone() {
                Screen::Home => return self.on_key_home(key),
                Screen::Database => return self.on_key_database(key),
                Screen::Scrape => return self.on_key_scrape(key),
                Screen::Events => return self.on_key_events(key),
                Screen::EventFights { .. } => return self.on_key_event_fights(key),
                Screen::FighterSearch => return self.on_key_search(key),
                Screen::Fighter { .. } => {}
                Screen::Predict => return self.on_key_predict(key),
                Screen::Model => return self.on_key_model(key),
            },
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::CONTROL)
    }

    fn ctx_screen(screen: KeyScreen) -> KeyCtx {
        KeyCtx {
            picker_open: false,
            radar_open: false,
            job_finished: None,
            screen,
        }
    }

    fn ctx_predict() -> KeyCtx {
        ctx_screen(KeyScreen::Predict)
    }

    fn ctx_home() -> KeyCtx {
        ctx_screen(KeyScreen::Other)
    }

    #[test]
    fn interpret_key_typing_q_s_p_on_predict_forwards() {
        let ctx = ctx_predict();
        for c in ['q', 's', 'p', 'r', 'u'] {
            assert_eq!(
                interpret_key(&press(KeyCode::Char(c)), &ctx),
                KeyIntent::Forward,
                "bare {c} on Predict must type, not fire a command"
            );
        }
        assert_eq!(
            interpret_key(&press(KeyCode::Char('q')), &ctx_home()),
            KeyIntent::Forward,
            "bare q on Home must not quit"
        );
    }

    #[test]
    fn interpret_key_ctrl_c_quits_and_ctrl_q_never_does() {
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('c')), &ctx_home()),
            KeyIntent::Quit
        );
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('C')), &ctx_predict()),
            KeyIntent::Quit
        );
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('q')), &ctx_home()),
            KeyIntent::Noop,
            "Ctrl+Q must never quit"
        );
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('Q')), &ctx_predict()),
            KeyIntent::Noop,
            "Ctrl+Q must never quit"
        );
        assert_eq!(
            interpret_key(&press(KeyCode::Char('q')), &ctx_home()),
            KeyIntent::Forward,
            "bare q must not quit"
        );
    }

    #[test]
    fn interpret_key_esc_closes_snapshot_picker_not_pop() {
        let mut ctx = ctx_predict();
        ctx.picker_open = true;
        assert_eq!(
            interpret_key(&press(KeyCode::Esc), &ctx),
            KeyIntent::CloseSnapshotPicker
        );
    }

    #[test]
    fn interpret_key_esc_closes_radar_not_pop() {
        let mut ctx = ctx_predict();
        ctx.radar_open = true;
        ctx.picker_open = true;
        assert_eq!(
            interpret_key(&press(KeyCode::Esc), &ctx),
            KeyIntent::CloseRadar
        );
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('r')), &ctx),
            KeyIntent::OpenRadar,
            "Ctrl+R should still toggle radar while the overlay is open"
        );
    }

    #[test]
    fn interpret_key_ctrl_r_opens_radar_on_fighter_screens() {
        for screen in [
            KeyScreen::Predict,
            KeyScreen::FighterSearch,
            KeyScreen::Fighter,
        ] {
            assert_eq!(
                interpret_key(&ctrl(KeyCode::Char('r')), &ctx_screen(screen)),
                KeyIntent::OpenRadar,
                "Ctrl+R on {screen:?} must open radar"
            );
            assert_eq!(
                interpret_key(&ctrl(KeyCode::Char('R')), &ctx_screen(screen)),
                KeyIntent::OpenRadar,
                "Ctrl+R (uppercase) on {screen:?} must open radar"
            );
        }
        assert_eq!(
            interpret_key(&press(KeyCode::Char('r')), &ctx_predict()),
            KeyIntent::Forward,
            "bare r on Predict must type, not open radar"
        );
    }

    #[test]
    fn interpret_key_ctrl_r_runs_the_scrape_and_does_nothing_on_model() {
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('r')), &ctx_screen(KeyScreen::Scrape)),
            KeyIntent::ScrapeRun
        );
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('r')), &ctx_screen(KeyScreen::Model)),
            KeyIntent::Noop
        );
    }

    #[test]
    fn interpret_key_ctrl_backspace_and_ctrl_h_clear_matchup() {
        let ctx = ctx_predict();
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Backspace), &ctx),
            KeyIntent::ClearMatchup
        );
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('h')), &ctx),
            KeyIntent::ClearMatchup
        );
        assert_eq!(
            interpret_key(&press(KeyCode::Backspace), &ctx),
            KeyIntent::Forward,
            "plain Backspace still edits the query"
        );
    }

    #[test]
    fn interpret_key_ctrl_letter_commands_and_unknown_is_noop() {
        let ctx = ctx_predict();
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('p')), &ctx),
            KeyIntent::PredictPrime
        );
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('s')), &ctx),
            KeyIntent::PredictToggleSnapshot
        );
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('u')), &ctx),
            KeyIntent::PredictUpcomingCard
        );
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('x')), &ctx),
            KeyIntent::Noop
        );

        let scrape = ctx_screen(KeyScreen::Scrape);
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('f')), &scrape),
            KeyIntent::ScrapeToggleFull
        );
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('s')), &scrape),
            KeyIntent::Noop
        );

        let model = ctx_screen(KeyScreen::Model);
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('t')), &model),
            KeyIntent::ModelTrain
        );
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('l')), &model),
            KeyIntent::ModelReload
        );
    }

    #[test]
    fn interpret_key_ctrl_s_toggles_snapshot_picker() {
        let mut ctx = ctx_predict();
        ctx.picker_open = true;
        assert_eq!(
            interpret_key(&ctrl(KeyCode::Char('s')), &ctx),
            KeyIntent::PredictToggleSnapshot
        );
        assert_eq!(
            interpret_key(&press(KeyCode::Esc), &ctx),
            KeyIntent::CloseSnapshotPicker
        );
    }
}
