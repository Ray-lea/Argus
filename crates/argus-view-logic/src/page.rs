//! The window's pages: which there are, in the navigation's order, and the
//! name each goes by in preferences, text keys and test controls.

/// Where Ctrl+F and `/` send the keyboard from a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchTarget {
    /// Stay on the current list page and focus the title bar's search box.
    TitleBar,
    /// Stay on the current page and focus its section rail's search box.
    SectionRail,
    /// Stay on the history page and focus its process table's search box.
    HistoryTable,
    /// Switch to the process page and focus the title bar's search box.
    Processes,
}

/// A page of the main window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Page {
    #[default]
    Processes,
    Performance,
    Services,
    Startup,
    Network,
    History,
    Events,
    Components,
    Settings,
    About,
}

impl Page {
    /// Every page, in navigation order (independent of keyboard shortcuts).
    pub const ALL: [Page; 10] = [
        Page::Processes,
        Page::Performance,
        Page::Services,
        Page::Startup,
        Page::Network,
        Page::History,
        Page::Events,
        Page::Components,
        Page::Settings,
        Page::About,
    ];

    /// The name saved preferences, text keys and test controls know the page
    /// by. It is part of what is saved, so it never changes.
    pub const fn as_str(self) -> &'static str {
        match self {
            Page::Processes => "processes",
            Page::Performance => "performance",
            Page::Services => "services",
            Page::Startup => "startup",
            Page::Network => "network",
            Page::History => "history",
            Page::Events => "events",
            Page::Components => "components",
            Page::Settings => "settings",
            Page::About => "about",
        }
    }

    /// The page of that name, if there is one.
    pub fn named(name: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|page| page.as_str() == name)
    }

    /// Where the page is in the navigation, from 0.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Keep existing shortcuts stable when inserting a page in the navigation.
    pub const fn digit(self) -> u8 {
        match self {
            Page::Processes => 1,
            Page::Performance => 2,
            Page::Services => 3,
            Page::Startup => 4,
            Page::Network => 5,
            Page::History => 6,
            Page::Components => 7,
            Page::Settings => 8,
            Page::About => 9,
            Page::Events => 0,
        }
    }

    /// The page Ctrl and `digit` go to.
    pub fn of_digit(digit: u8) -> Option<Page> {
        Page::ALL.into_iter().find(|page| page.digit() == digit)
    }

    /// The page after this one in the navigation's order (Ctrl+Tab), or
    /// before it with `back` (Ctrl+Shift+Tab), going round at either end.
    pub const fn cycle(self, back: bool) -> Page {
        let count = Page::ALL.len();
        let step = if back { count - 1 } else { 1 };
        Page::ALL[(self.index() + step) % count]
    }

    /// Whether the page is a list of rows, which can be searched, selected
    /// and copied: processes, services, startup entries, connections and
    /// events.
    pub const fn is_list(self) -> bool {
        matches!(
            self,
            Page::Processes | Page::Services | Page::Startup | Page::Network | Page::Events
        )
    }

    /// Where Ctrl+F and `/` send the keyboard from this page; `history_table`
    /// is whether the history page currently draws its process table (system
    /// history, rather than the process observation subpage).
    pub const fn search_target(self, history_table: bool) -> SearchTarget {
        match self {
            Page::Processes | Page::Services | Page::Startup | Page::Network | Page::Events => {
                SearchTarget::TitleBar
            }
            Page::Components | Page::Settings => SearchTarget::SectionRail,
            Page::History => {
                if history_table {
                    SearchTarget::HistoryTable
                } else {
                    SearchTarget::Processes
                }
            }
            Page::Performance | Page::About => SearchTarget::Processes,
        }
    }

    /// Whether a start can open on the page (the `startPage` preference):
    /// all but Components, Settings and About.
    pub const fn opens_at_start(self) -> bool {
        !matches!(self, Page::Components | Page::Settings | Page::About)
    }

    /// The page a start opens on: the saved `startPage` when it names a page
    /// a start can open on, the process page otherwise.
    pub fn at_start(saved: Option<&str>) -> Page {
        saved
            .and_then(Page::named)
            .filter(|page| page.opens_at_start())
            .unwrap_or_default()
    }
}

impl std::fmt::Display for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl serde::Serialize for Page {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::{Page, SearchTarget};

    #[test]
    fn search_stays_on_pages_with_a_search_box_and_falls_back_to_processes() {
        for page in [
            Page::Processes,
            Page::Services,
            Page::Startup,
            Page::Network,
            Page::Events,
        ] {
            assert_eq!(page.search_target(true), SearchTarget::TitleBar, "{page}");
            assert_eq!(page.search_target(false), SearchTarget::TitleBar, "{page}");
        }
        for page in [Page::Components, Page::Settings] {
            assert_eq!(
                page.search_target(true),
                SearchTarget::SectionRail,
                "{page}"
            );
            assert_eq!(
                page.search_target(false),
                SearchTarget::SectionRail,
                "{page}"
            );
        }
        assert_eq!(
            Page::History.search_target(true),
            SearchTarget::HistoryTable
        );
        assert_eq!(Page::History.search_target(false), SearchTarget::Processes);
        for page in [Page::Performance, Page::About] {
            assert_eq!(page.search_target(true), SearchTarget::Processes, "{page}");
            assert_eq!(page.search_target(false), SearchTarget::Processes, "{page}");
        }
    }

    #[test]
    fn every_page_is_found_by_its_name_at_its_place() {
        for (index, page) in Page::ALL.into_iter().enumerate() {
            assert_eq!(page.index(), index);
            assert_eq!(Page::named(page.as_str()), Some(page));
            assert_eq!(page.to_string(), page.as_str());
            assert_eq!(
                serde_json::to_value(page).unwrap(),
                serde_json::Value::from(page.as_str())
            );
        }
        assert_eq!(Page::named("connections"), None);
        assert_eq!(Page::named(""), None);
    }

    #[test]
    fn ctrl_and_a_digit_reach_every_page_without_renumbering_existing_shortcuts() {
        assert_eq!(Page::Processes.digit(), 1);
        assert_eq!(Page::History.digit(), 6);
        assert_eq!(Page::Events.digit(), 0);
        assert_eq!(Page::Components.digit(), 7);
        assert_eq!(Page::Settings.digit(), 8);
        assert_eq!(Page::About.digit(), 9);
        let mut digits: Vec<u8> = Page::ALL.into_iter().map(Page::digit).collect();
        digits.sort_unstable();
        assert_eq!(digits, (0..=9).collect::<Vec<u8>>());
        for page in Page::ALL {
            assert_eq!(Page::of_digit(page.digit()), Some(page));
        }
        assert_eq!(Page::of_digit(10), None);
    }

    #[test]
    fn the_event_page_is_a_list_a_start_can_open_on() {
        assert!(Page::Events.is_list());
        assert_eq!(Page::at_start(Some("events")), Page::Events);
    }

    #[test]
    fn the_navigation_goes_round_at_either_end() {
        assert_eq!(Page::Processes.cycle(false), Page::Performance);
        assert_eq!(Page::About.cycle(false), Page::Processes);
        assert_eq!(Page::Processes.cycle(true), Page::About);
        for page in Page::ALL {
            assert_eq!(page.cycle(false).cycle(true), page);
        }
    }

    #[test]
    fn a_start_opens_on_a_saved_page_that_shows_data() {
        assert_eq!(Page::at_start(Some("history")), Page::History);
        for saved in [
            Some("settings"),
            Some("about"),
            Some("components"),
            Some("nowhere"),
            None,
        ] {
            assert_eq!(Page::at_start(saved), Page::Processes);
        }
    }
}
