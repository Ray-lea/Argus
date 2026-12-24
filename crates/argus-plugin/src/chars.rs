//! Which characters a text may hold.
use crate::Script;

/// Combining marks in a row a text may stack on one letter: no writing
/// system needs more, and a tall stack draws over the lines around it.
const MOST_MARKS: usize = 4;

/// A character no text needs: controls, characters that turn the text
/// around or are not shown, private use, and those not meant for text.
fn refused(c: char) -> bool {
    if c == '\n' || c == '\t' {
        return false;
    }
    c.is_control()
        || matches!(c,
            // Soft hyphen, grapheme joiner, Arabic letter mark.
            '\u{ad}' | '\u{34f}' | '\u{61c}'
            // Letters drawn as nothing (Hangul fillers, Khmer vowels, Braille blank).
            | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{2800}' | '\u{3164}' | '\u{ffa0}'
            // Mongolian selectors.
            | '\u{180b}'..='\u{180f}'
            // Zero width space, direction marks, line and paragraph
            // separators, embeddings, overrides and isolates.
            | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{e000}'..='\u{f8ff}'
            | '\u{fdd0}'..='\u{fdef}'
            | '\u{feff}'
            // Interlinear marks, the object character the interface puts its
            // icons in place of, the replacement character, non-characters.
            | '\u{fff0}'..='\u{ffff}'
            | '\u{1d173}'..='\u{1d17a}'
            // Tags, further selectors, private use planes.
            | '\u{e0000}'..='\u{10ffff}')
        || (c as u32) & 0xfffe == 0xfffe
}

fn joiner(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}')
}

fn mark(c: char) -> bool {
    matches!(c,
        '\u{300}'..='\u{36f}' | '\u{483}'..='\u{489}' | '\u{591}'..='\u{5bd}' | '\u{5bf}' | '\u{5c1}'
        | '\u{5c2}' | '\u{5c4}' | '\u{5c5}' | '\u{610}'..='\u{61a}' | '\u{64b}'..='\u{65f}' | '\u{670}'
        | '\u{6d6}'..='\u{6dc}' | '\u{6df}'..='\u{6e4}' | '\u{730}'..='\u{74a}' | '\u{7a6}'..='\u{7b0}'
        | '\u{e31}' | '\u{e34}'..='\u{e3a}' | '\u{e47}'..='\u{e4e}' | '\u{eb1}' | '\u{eb4}'..='\u{ebc}'
        | '\u{ec8}'..='\u{ece}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}'
        | '\u{20d0}'..='\u{20ff}' | '\u{3099}' | '\u{309a}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{fe20}'..='\u{fe2f}')
}

/// Whether every character of `text` is one a text in `script` may hold.
pub(crate) fn allowed(text: &str, script: Script) -> bool {
    let mut marks = 0;
    let mut previous = ' ';
    for c in text.chars() {
        // Most letters of most plugins.
        if matches!(c, ' '..='~') {
            (marks, previous) = (0, c);
            continue;
        }
        if joiner(c) {
            // Only inside a word of a script that joins letters by it.
            if !script.joins()
                || previous.is_ascii()
                || !previous.is_alphanumeric() && !combines(previous)
            {
                return false;
            }
        } else if refused(c) {
            return false;
        }
        marks = if mark(c) { marks + 1 } else { 0 };
        if marks > MOST_MARKS {
            return false;
        }
        previous = c;
    }
    true
}

/// Signs of the Indic scripts a joiner may follow, as a virama: not letters
/// to `char`, and not counted as stacked marks.
fn combines(c: char) -> bool {
    matches!(c, '\u{900}'..='\u{dff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}')
        || mark(c)
}

/// Whether `c` is not seen as itself in a line of text: what [`load`]
/// refuses, line breaks and tabs, and joiners. For text made into a name.
///
/// [`load`]: crate::load_language
pub fn is_hidden(c: char) -> bool {
    refused(c) || joiner(c) || matches!(c, '\n' | '\t')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_and_turning_characters_are_refused() {
        for c in [
            '\0',
            '\u{1}',
            '\u{2}',
            '\r',
            '\u{1b}',
            '\u{7f}',
            '\u{85}',
            '\u{ad}',
            '\u{200b}',
            '\u{200e}',
            '\u{200f}',
            '\u{61c}',
            '\u{2028}',
            '\u{202e}',
            '\u{2066}',
            '\u{2069}',
            '\u{feff}',
            '\u{fffc}',
            '\u{ffff}',
            '\u{e000}',
            '\u{e0041}',
            '\u{10ffff}',
            '\u{3164}',
            '\u{1fffe}',
        ] {
            assert!(
                !allowed(&format!("a{c}b"), Script::Latin),
                "U+{:04X}",
                c as u32
            );
            assert!(is_hidden(c), "U+{:04X}", c as u32);
        }
        for text in [
            "Processen",
            "tab\tand\nline",
            "1\u{a0}000\u{202f}%",
            "Русский – «да»",
            "العَرَبِيَّة",
            "日本語、한국어",
            "⚠\u{fe0f} 😀",
        ] {
            assert!(allowed(text, Script::Latin), "{text}");
        }
    }

    #[test]
    fn joiners_stay_inside_words_of_scripts_that_use_them() {
        assert!(allowed("می\u{200c}شود", Script::Arabic));
        assert!(allowed("क्\u{200d}ष", Script::Devanagari));
        assert!(!allowed("می\u{200c}شود", Script::Latin));
        assert!(!allowed("pay\u{200d}pal", Script::Arabic));
        assert!(!allowed("\u{200c}شود", Script::Arabic));
        assert!(!allowed("می\u{200c}\u{200c}شود", Script::Arabic));
    }

    #[test]
    fn marks_do_not_pile_up() {
        assert!(allowed("e\u{301}\u{302}\u{303}\u{304}", Script::Latin));
        assert!(!allowed(
            "e\u{301}\u{302}\u{303}\u{304}\u{305}",
            Script::Latin
        ));
    }
}
