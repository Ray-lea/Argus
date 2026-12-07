//! Case folding for search boxes: the query and the text searched are folded
//! the same way, then compared as substrings.
//!
//! Unicode's default lowercase turns the Turkish capital `İ` into `i` followed
//! by a combining dot (U+0307), so "izin" would not find "İzinler", and the
//! dotless `ı` stays apart from `I`. Search folds both to a plain `i`, so a
//! query matches whichever of the four letters the text uses.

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

#[cfg(test)]
mod tests {
    use super::{contains, fold};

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
