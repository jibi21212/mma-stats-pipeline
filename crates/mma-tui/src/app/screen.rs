//! The screens on the navigation stack and the two menus.

/// One screen in the navigation stack. The current screen is the LAST element of
/// `App.nav`; pushing navigates deeper, popping goes back. `Home` is always the
/// bottom of the stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Screen {
    /// Landing screen: one-shot intro poster + the 4-item top menu.
    Home,
    /// Run the Go scraper (async) with toggleable options.
    Scrape,
    /// Database hub sub-menu: "Browse events" / "Find a fighter".
    Database,
    /// Browse events list (Database -> Browse events).
    Events,
    /// Fights on one event (Events -> select an event).
    EventFights { event_id: i64 },
    /// Live fuzzy fighter search (Database -> Find a fighter).
    FighterSearch,
    /// A single fighter's annotated career profile.
    Fighter { name: String },
    /// Pick two fighters and run a prediction.
    Predict,
    /// Model status / metrics + (async) train / reload actions.
    Model,
}

impl Screen {
    /// Human-readable title for the header.
    pub fn title(&self) -> String {
        match self {
            Screen::Home => "Home".to_string(),
            Screen::Scrape => "Scrape".to_string(),
            Screen::Database => "Database".to_string(),
            Screen::Events => "Events".to_string(),
            Screen::EventFights { .. } => "Fight card".to_string(),
            Screen::FighterSearch => "Find a fighter".to_string(),
            Screen::Fighter { name } => name.clone(),
            Screen::Predict => "Predict".to_string(),
            Screen::Model => "Model".to_string(),
        }
    }

    /// Contextual footer hint string for this screen (without job overlay).
    pub fn footer_hint(&self) -> &'static str {
        match self {
            Screen::Home => "↑↓ move · ⏎ select · ^C quit",
            Screen::Database => "↑↓ move · ⏎ select · Esc Back · Home · ^C quit",
            Screen::Scrape => {
                "^F full · +/- limit · [/] rate · ⏎/^R run · Esc Back · Home · ^C quit"
            }
            Screen::Events => "↑↓ move · ⏎ open card · Esc Back · Home · ^C quit",
            Screen::EventFights { .. } => "↑↓ move · ⏎ fighter · Esc Back · Home · ^C quit",
            Screen::FighterSearch => {
                "type to search · ↑↓ move · ⏎ open · ^R radar · Esc Back · Home · ^C quit"
            }
            Screen::Fighter { .. } => "^R radar · Esc Back · Home · ^C quit",
            Screen::Predict => {
                "type · ↑↓ pick · ⏎ choose · ←→ slot · ⇥ class · ^P/^S/^U · ^R radar · ^⌫ clear · Esc Back · ^C quit"
            }
            Screen::Model => "⏎/^T train · ^L reload · Esc Back · Home · ^C quit",
        }
    }
}

/// The 4 top-level menu options on Home, in display order.
pub const HOME_MENU: [(&str, &str); 4] = [
    ("Scrape", "refresh data/ufc.db with the Go scraper"),
    ("Database", "browse events & cards, or find a fighter"),
    ("Predict", "pick two fighters, get a win probability"),
    ("Model", "view metrics, train or reload the model"),
];

/// The 2 Database sub-menu paths, in display order.
pub const DATABASE_MENU: [(&str, &str); 2] = [
    ("Browse events", "events -> a card -> a fighter profile"),
    (
        "Find a fighter",
        "fuzzy search by name -> a fighter profile",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Build the nav-stack ops without a real DB/engine by exercising the pure
    /// `Vec<Screen>` helpers directly. (App::push/pop trigger I/O loaders, so the
    /// stack semantics themselves are tested through a bare Vec mirror.)
    #[test]
    fn screen_titles_are_stable() {
        assert_eq!(Screen::Home.title(), "Home");
        assert_eq!(Screen::Database.title(), "Database");
        assert_eq!(Screen::EventFights { event_id: 1 }.title(), "Fight card");
        assert_eq!(
            Screen::Fighter {
                name: "Jon Jones".into()
            }
            .title(),
            "Jon Jones"
        );
    }

    #[test]
    fn nav_stack_push_pop_home_semantics() {
        // Mirror the App nav-stack invariants on a bare Vec.
        let mut nav = vec![Screen::Home];
        nav.push(Screen::Database);
        nav.push(Screen::FighterSearch);
        assert_eq!(nav.last(), Some(&Screen::FighterSearch));

        // pop one level
        nav.pop();
        assert_eq!(nav.last(), Some(&Screen::Database));

        // Home reset: truncate to root
        nav.truncate(1);
        assert_eq!(nav, vec![Screen::Home]);

        // pop at root is a no-op guard (len stays 1)
        if nav.len() > 1 {
            nav.pop();
        }
        assert_eq!(nav, vec![Screen::Home]);
    }

    #[test]
    fn home_menu_has_four_entries_in_order() {
        let labels: Vec<&str> = HOME_MENU.iter().map(|(k, _)| *k).collect();
        assert_eq!(labels, vec!["Scrape", "Database", "Predict", "Model"]);
    }

    #[test]
    fn database_menu_has_two_paths() {
        let labels: Vec<&str> = DATABASE_MENU.iter().map(|(k, _)| *k).collect();
        assert_eq!(labels, vec!["Browse events", "Find a fighter"]);
    }

    #[test]
    fn home_menu_selection_clamps() {
        // Simulate Up/Down arithmetic used in on_key_home.
        let mut sel: usize = 0;
        sel = sel.saturating_sub(1); // up at top
        assert_eq!(sel, 0);
        for _ in 0..10 {
            if sel + 1 < HOME_MENU.len() {
                sel += 1;
            }
        }
        assert_eq!(sel, HOME_MENU.len() - 1);
    }

    #[test]
    fn footer_hints_use_ctrl_letter_chords() {
        assert!(Screen::Home.footer_hint().contains("^C quit"));
        assert!(!Screen::Home.footer_hint().contains("^Q"));
        assert!(!Screen::Home.footer_hint().contains("q Quit"));
        let predict = Screen::Predict.footer_hint();
        assert!(predict.contains("^P/^S/^U"));
        assert!(predict.contains("^R radar"));
        assert!(predict.contains("^⌫ clear"));
        assert!(predict.contains("^C quit"));
        assert!(!predict.contains("^Q"));
        assert!(Screen::FighterSearch.footer_hint().contains("^R radar"));
        assert!(
            Screen::Fighter { name: "x".into() }
                .footer_hint()
                .contains("^R radar")
        );
        assert!(Screen::Scrape.footer_hint().contains("^F full"));
        assert!(Screen::Scrape.footer_hint().contains("⏎/^R run"));
        assert!(!Screen::Scrape.footer_hint().contains("radar"));
        assert!(!Screen::Scrape.footer_hint().contains("^Q"));
        assert!(Screen::Model.footer_hint().contains("^T train"));
        assert!(Screen::Model.footer_hint().contains("^L reload"));
        assert!(!Screen::Model.footer_hint().contains("^R"));
        assert!(!Screen::Model.footer_hint().contains("^Q"));
    }
}
