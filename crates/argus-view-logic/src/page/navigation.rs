//! A hidden page keeps its position and its shortcut.
use super::Page;
use serde_json::{Value, json};

impl Page {
    /// New pages stay visible until explicitly made optional.
    pub const fn always_visible(self) -> bool {
        !matches!(
            self,
            Page::Services
                | Page::Startup
                | Page::Network
                | Page::History
                | Page::Components
                | Page::About
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Navigation {
    order: [Page; Page::ALL.len()],
    // Indexed by Page::index, independent of the display order.
    hidden: [bool; Page::ALL.len()],
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            order: Page::ALL,
            hidden: [false; Page::ALL.len()],
        }
    }
}

fn pages(value: &Value) -> impl Iterator<Item = Page> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| Page::named(item.as_str()?))
}

impl Navigation {
    pub fn from_value(value: &Value) -> Self {
        let mut nav = Self::default();
        // Keep the first occurrence and append missing or newly added pages.
        let mut filled = 0;
        for page in pages(&value["order"]).chain(Page::ALL) {
            if !nav.order[..filled].contains(&page) {
                nav.order[filled] = page;
                filled += 1;
            }
        }
        for page in pages(&value["hidden"]) {
            nav.set_visible(page, false);
        }
        nav
    }

    pub fn value(&self) -> Value {
        let hidden: Vec<_> = Page::ALL
            .into_iter()
            .filter(|page| !self.is_visible(*page))
            .collect();
        json!({ "order": self.order, "hidden": hidden })
    }

    pub fn order(&self) -> &[Page] {
        &self.order
    }

    pub fn position(&self, page: Page) -> usize {
        self.order.iter().position(|p| *p == page).unwrap()
    }

    pub fn is_visible(&self, page: Page) -> bool {
        !self.hidden[page.index()]
    }

    pub fn set_visible(&mut self, page: Page, visible: bool) {
        self.hidden[page.index()] = !visible && !page.always_visible();
    }

    /// The destination is the final index in the full list, including hidden pages.
    pub fn move_to(&mut self, page: Page, index: usize) {
        if index >= self.order.len() {
            return;
        }
        let from = self.position(page);
        if from < index {
            self.order[from..=index].rotate_left(1);
        } else if from > index {
            self.order[index..=from].rotate_right(1);
        }
    }

    /// Ctrl+Tab also works from a hidden page opened by its shortcut.
    pub fn cycle(&self, current: Page, back: bool) -> Page {
        let count = self.order.len();
        let step = if back { count - 1 } else { 1 };
        let mut index = self.position(current);
        loop {
            index = (index + step) % count;
            let page = self.order[index];
            if self.is_visible(page) {
                return page;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Navigation, Page};
    use serde_json::json;

    #[test]
    fn defaults_follow_the_original_navigation() {
        let nav = Navigation::default();
        assert_eq!(nav.order(), Page::ALL);
        for page in Page::ALL {
            assert!(nav.is_visible(page));
            for back in [false, true] {
                assert_eq!(nav.cycle(page, back), page.cycle(back));
            }
        }
        for invalid in [json!(null), json!({"order": 1, "hidden": "about"})] {
            assert_eq!(Navigation::from_value(&invalid), nav);
        }
    }

    #[test]
    fn saved_preferences_keep_each_page_once_and_protect_required_pages() {
        let nav = Navigation::from_value(&json!({
            "order": ["about", 3, "unknown", "about", "performance"],
            "hidden": ["unknown", false, "about", "about", "settings", "processes", "performance"]
        }));
        let mut expected = Navigation::default();
        expected.move_to(Page::About, 0);
        expected.move_to(Page::Performance, 1);
        expected.set_visible(Page::About, false);
        assert_eq!(nav, expected);
        assert_eq!(nav.value()["hidden"], json!(["about"]));
        assert_eq!(Navigation::from_value(&nav.value()), nav);
    }

    #[test]
    fn moves_keep_visibility_and_cycle_skips_hidden_pages_in_both_directions() {
        let mut nav = Navigation::default();
        for page in Page::ALL {
            nav.set_visible(page, false);
        }
        nav.move_to(Page::Settings, 0);
        nav.move_to(Page::Processes, Page::ALL.len() - 1);
        nav.move_to(Page::Services, 0);
        assert_eq!(nav.position(Page::Services), 0);
        assert_eq!(nav.position(Page::Processes), Page::ALL.len() - 1);
        for page in [Page::Settings, Page::Performance, Page::Processes] {
            assert!(nav.is_visible(page));
        }
        for page in [
            Page::Services,
            Page::Startup,
            Page::Network,
            Page::History,
            Page::Components,
            Page::About,
        ] {
            assert!(!nav.is_visible(page));
        }
        assert_eq!(nav.cycle(Page::Processes, false), Page::Settings);
        assert_eq!(nav.cycle(Page::Settings, true), Page::Processes);
        assert_eq!(nav.cycle(Page::Services, false), Page::Settings);
        assert_eq!(nav.cycle(Page::History, true), Page::Performance);
        nav.set_visible(Page::Services, true);
        assert_eq!(nav.cycle(Page::Processes, false), Page::Services);
        assert_eq!(nav.cycle(Page::Settings, true), Page::Services);
    }
}
