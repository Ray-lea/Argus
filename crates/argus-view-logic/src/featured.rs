//! Featured processes: the programs kept in view while working on them, such
//! as the app under development and the tools beside it. The list is kept
//! apart from the search box: entries are added one at a time (by name in
//! their dialog, or from a process's menu) and stay until removed. The
//! process page can show only the processes they name.
//!
//! An entry names a process by its executable name or a part of it: `argus`
//! features `argus.exe` and `argus-helper.exe`, `argus.exe` only that one.
//! Case does not matter.

use argus_core::ProcessRow;

/// The preference holding the entries (`Vec<String>`), in the order added.
pub const PREFERENCE: &str = "processes.featured";

/// The preference that shows only featured processes on the process page.
pub const ONLY: &str = "processes.featuredOnly";

/// At most this many entries are kept.
pub const LIMIT: usize = 100;

/// The longest entry kept, in characters.
const LONGEST: usize = 260;

/// `text` as an entry: trimmed, without quotes around it. None for an empty
/// or overlong text.
pub fn normalize(text: &str) -> Option<String> {
    let text = text.trim().trim_matches('"').trim();
    (!text.is_empty() && text.chars().count() <= LONGEST).then(|| text.to_owned())
}

/// The entries a text box names: several at once when separated by `|`,
/// commas, semicolons or line breaks, as a search or a list pasted in would be.
pub fn entries(text: &str) -> Vec<String> {
    text.split(['|', ',', ';', '\n', '\r', '，', '；'])
        .filter_map(normalize)
        .collect()
}

/// The saved entries, in the order added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Featured {
    names: Vec<String>,
    /// `names`, folded for matching.
    folded: Vec<String>,
}

impl Featured {
    /// The entries as saved, without blank ones or repeats.
    pub fn new(saved: Vec<String>) -> Self {
        let mut featured = Self::default();
        for name in saved {
            featured.add(&name);
        }
        featured
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Whether `name` is an entry itself (case aside).
    pub fn has(&self, name: &str) -> bool {
        normalize(name).is_some_and(|name| self.folded.contains(&crate::search_fold::fold(&name)))
    }

    /// Adds `name` unless it is blank, an entry already, or the list is full.
    /// Whether the list changed.
    pub fn add(&mut self, name: &str) -> bool {
        let Some(name) = normalize(name) else {
            return false;
        };
        let folded = crate::search_fold::fold(&name);
        if self.folded.contains(&folded) || self.names.len() >= LIMIT {
            return false;
        }
        self.names.push(name);
        self.folded.push(folded);
        true
    }

    /// Whether adding all of `names` keeps the list within [`LIMIT`]: those
    /// that are new (case aside, blank ones and repeats left out) fit in the
    /// room left. Callers add a set of names whole or not at all.
    pub fn fits(&self, names: &[String]) -> bool {
        let mut new: Vec<String> = Vec::new();
        for name in names.iter().filter_map(|name| normalize(name)) {
            let folded = crate::search_fold::fold(&name);
            if !self.folded.contains(&folded) && !new.contains(&folded) {
                new.push(folded);
            }
        }
        self.names.len() + new.len() <= LIMIT
    }

    /// Removes the entry `name` (case aside). Whether the list changed.
    pub fn remove(&mut self, name: &str) -> bool {
        let Some(name) = normalize(name) else {
            return false;
        };
        let folded = crate::search_fold::fold(&name);
        match self.folded.iter().position(|entry| *entry == folded) {
            Some(index) => {
                self.names.remove(index);
                self.folded.remove(index);
                true
            }
            None => false,
        }
    }

    /// Whether an entry names the executable `name`.
    pub fn names_executable(&self, name: &str) -> bool {
        self.folded
            .iter()
            .any(|entry| crate::search_fold::contains(name, entry))
    }

    /// Whether an entry names `process`.
    pub fn features(&self, process: &ProcessRow) -> bool {
        self.names_executable(&process.name)
    }

    /// How many of `processes` each entry names, in the entries' order.
    pub fn running(&self, processes: &[ProcessRow]) -> Vec<usize> {
        self.folded
            .iter()
            .map(|entry| {
                processes
                    .iter()
                    .filter(|p| crate::search_fold::contains(&p.name, entry))
                    .count()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Featured, LIMIT, entries, normalize};

    #[test]
    fn a_text_box_may_name_several_entries() {
        assert_eq!(entries(" pobt | noop |"), ["pobt", "noop"]);
        assert_eq!(entries("a.exe, b.exe；c"), ["a.exe", "b.exe", "c"]);
        assert_eq!(entries("argus.exe"), ["argus.exe"]);
        assert!(entries(" | , ").is_empty());
    }

    #[test]
    fn each_entry_counts_the_processes_it_names() {
        let process = |name: &str| argus_core::ProcessRow {
            name: name.into(),
            ..Default::default()
        };
        let processes = [
            process("argus.exe"),
            process("Argus-Helper.exe"),
            process("code.exe"),
        ];
        let featured = Featured::new(vec!["argus".into(), "code.exe".into(), "nsh".into()]);
        assert_eq!(featured.running(&processes), [2, 1, 0]);
    }

    #[test]
    fn entries_are_trimmed_and_kept_once() {
        assert_eq!(normalize("  \"Argus.exe\" "), Some("Argus.exe".into()));
        assert_eq!(normalize(" "), None);
        assert_eq!(normalize(&"a".repeat(261)), None);
        let featured = Featured::new(vec![
            "argus".into(),
            " ".into(),
            "ARGUS".into(),
            "code.exe".into(),
        ]);
        assert_eq!(featured.names(), ["argus", "code.exe"]);
        assert!(featured.has("Code.EXE"));
        assert!(!featured.has("code"));
    }

    #[test]
    fn adding_and_removing_one_at_a_time() {
        let mut featured = Featured::default();
        assert!(featured.add("claude"));
        assert!(!featured.add(" Claude "));
        assert!(!featured.add(""));
        assert!(featured.add("devenv.exe"));
        assert!(featured.remove("CLAUDE"));
        assert!(!featured.remove("claude"));
        assert_eq!(featured.names(), ["devenv.exe"]);
        for n in 0..LIMIT + 5 {
            featured.add(&format!("p{n}"));
        }
        assert_eq!(featured.names().len(), LIMIT);
    }

    #[test]
    fn a_set_of_names_fits_whole_or_not_at_all() {
        let mut featured = Featured::default();
        for n in 0..LIMIT - 1 {
            featured.add(&format!("p{n}"));
        }
        let one_new = |name: &str| vec![name.to_owned(), "P0".to_owned(), " ".to_owned()];
        // One slot left: one new name fits, with entries already there aside.
        assert!(featured.fits(&one_new("a.exe")));
        // Repeats of one new name count once.
        assert!(featured.fits(&["a.exe".into(), "A.EXE".into()]));
        // Two new names do not.
        assert!(!featured.fits(&["a.exe".into(), "b.exe".into()]));
        featured.add("a.exe");
        assert!(featured.fits(&["p1".into()]));
        assert!(!featured.fits(&["c.exe".into()]));
    }

    #[test]
    fn an_entry_names_executables_that_contain_it() {
        let featured = Featured::new(vec!["argus".into(), "Code.exe".into()]);
        assert!(featured.names_executable("argus.exe"));
        assert!(featured.names_executable("Argus-Helper.exe"));
        assert!(featured.names_executable("code.exe"));
        assert!(!featured.names_executable("code-tunnel.exe"));
        assert!(!featured.names_executable("svchost.exe"));
        assert!(!Featured::default().names_executable("argus.exe"));
    }
}
