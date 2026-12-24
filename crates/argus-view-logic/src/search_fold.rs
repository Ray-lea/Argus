//! Case folding for search boxes: the query and the text searched are folded
//! the same way, then compared as substrings.
//!
//! Unicode's default lowercase turns the Turkish capital `İ` into `i` followed
//! by a combining dot (U+0307), so "izin" would not find "İzinler", and the
//! dotless `ı` stays apart from `I`. Search folds both to a plain `i`, so a
//! query matches whichever of the four letters the text uses.
//!
//! A search box may name several terms at once (`ar|claude`, [`Query`]).

/// `text` in lower case, with the Turkish `İ` and `ı` folded to `i`.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            'İ' | 'ı' => out.push('i'),
            _ => out.extend(ch.to_lowercase()),
        }
    }
    out
}

/// Whether `haystack` contains `needle`, which is already folded with
/// [`fold`]. Allocates nothing when both are ASCII.
pub fn contains(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle.is_ascii() {
        return haystack.len() >= needle.len()
            && haystack
                .as_bytes()
                .windows(needle.len())
                .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()));
    }
    fold(haystack).contains(needle)
}

/// What a search box asks for: one or more terms separated by `|`, each
/// trimmed and folded with [`fold`]. A text is found when it contains any of
/// them, so `ar|claude` finds both Argus and Claude. Empty terms (`a||b`, a
/// trailing `|` while typing) are left out; a query without terms finds
/// everything.
/// Checks whether decimal `pid` starts with `prefix` without heap allocation.
pub fn pid_starts_with(mut pid: u32, prefix: &str) -> bool {
    let mut buf = [0u8; 10];
    let mut pos = buf.len();
    loop {
        pos -= 1;
        buf[pos] = b'0' + (pid % 10) as u8;
        pid /= 10;
        if pid == 0 {
            break;
        }
    }
    buf[pos..].starts_with(prefix.as_bytes())
}

/// Whether a search box's `text` names no term (blank, or only `|` and
/// spaces), so the list shows unfiltered: [`Query::parse`] would be empty.
/// Checks without allocating, for the guards that run on every frame.
pub fn is_blank(text: &str) -> bool {
    text.split('|').all(|term| term.trim().is_empty())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    terms: Vec<String>,
}

impl Query {
    pub fn parse(text: &str) -> Self {
        let mut terms: Vec<String> = Vec::new();
        for term in text.split('|').map(str::trim).filter(|t| !t.is_empty()) {
            let term = fold(term);
            if !terms.contains(&term) {
                terms.push(term);
            }
        }
        Self { terms }
    }

    /// No terms: the search shows everything.
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// The folded terms, in the order typed.
    pub fn terms(&self) -> &[String] {
        &self.terms
    }

    /// Whether `haystack` contains any term; true when there are none.
    pub fn finds(&self, haystack: &str) -> bool {
        self.terms.is_empty() || self.terms.iter().any(|term| contains(haystack, term))
    }

    /// Whether `haystack` contains any term other than one made only of
    /// digits; false when there is no such term. For long texts full of
    /// numbers, such as command lines, where a process ID typed in the box
    /// would otherwise also find unrelated processes.
    pub fn finds_text(&self, haystack: &str) -> bool {
        self.terms
            .iter()
            .any(|term| !is_digits(term) && contains(haystack, term))
    }

    /// Whether any term made only of digits starts `pid`'s decimal form.
    pub fn finds_pid(&self, pid: u32) -> bool {
        self.digit_terms().any(|term| pid_starts_with(pid, term))
    }

    /// Whether any term made only of digits is `number`.
    pub fn finds_number(&self, number: u64) -> bool {
        self.digit_terms()
            .any(|term| term.parse::<u64>().is_ok_and(|n| n == number))
    }

    fn digit_terms(&self) -> impl Iterator<Item = &str> {
        self.terms
            .iter()
            .map(String::as_str)
            .filter(|term| is_digits(term))
    }
}

fn is_digits(term: &str) -> bool {
    term.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::{Query, contains, fold, is_blank};

    #[test]
    fn a_query_finds_any_of_its_terms() {
        let query = Query::parse(" Ar | claude ||");
        assert_eq!(query.terms(), ["ar", "claude"]);
        assert!(query.finds("Argus.exe"));
        assert!(query.finds("CLAUDE.EXE"));
        assert!(!query.finds("code.exe"));
        // One term is a plain search, as before.
        assert_eq!(Query::parse("svchost").terms(), ["svchost"]);
        // Repeated terms count once; only separators and spaces mean no terms.
        assert_eq!(Query::parse("a|A").terms(), ["a"]);
        for blank in ["", "  ", "|", " | | "] {
            let query = Query::parse(blank);
            assert!(query.is_empty(), "{blank:?}");
            assert!(query.finds("anything"));
            assert!(is_blank(blank), "{blank:?}");
        }
        for text in ["a", " |a", "a|", "|| b |"] {
            assert!(!is_blank(text), "{text:?}");
            assert!(!Query::parse(text).is_empty(), "{text:?}");
        }
    }

    #[test]
    fn digit_terms_find_process_ids() {
        let query = Query::parse("42|code");
        assert!(query.finds_pid(4200));
        assert!(!query.finds_pid(1420));
        assert!(query.finds_number(42));
        assert!(!query.finds_number(420));
        assert!(!Query::parse("code").finds_pid(42));
    }

    #[test]
    fn text_search_leaves_digit_terms_to_the_process_id() {
        let line = r#""node.exe" server.js --port 4200"#;
        assert!(!Query::parse("4200").finds_text(line));
        assert!(Query::parse("4200|server").finds_text(line));
        assert!(Query::parse("port 4200").finds_text(line));
        assert!(!Query::parse("").finds_text(line));
    }

    #[test]
    fn turkish_i_forms_match_each_other() {
        for text in ["İzinler", "izinler", "IZINLER", "ızınler"] {
            for query in ["izin", "İzin", "IZIN", "ızın"] {
                assert!(contains(text, &fold(query)), "{text} / {query}");
            }
        }
        // The capital İ folds to one letter, not `i` plus a combining dot.
        assert_eq!(fold("İŞLEM"), "işlem");
        assert!(contains("İşlemler", &fold("işlem")));
        assert!(contains("Sıcaklık", &fold("sicaklik")));
    }

    #[test]
    fn other_scripts_fold_as_before() {
        assert_eq!(fold("Größe"), "größe");
        assert_eq!(fold("ПРОЦЕСС"), "процесс");
        assert!(contains("SVCHOST.EXE", &fold("svchost")));
        assert!(contains("文字处理", &fold("处理")));
        assert!(contains("anything", ""));
        assert!(!contains("abc", "abcd"));
    }
}
