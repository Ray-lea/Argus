//! Which characters a text and a name may hold.

/// What the interface puts its icons and keys in place of when it draws a
/// text; the marks it uses besides are control characters.
const OBJECT: char = '\u{fffc}';

/// Whether `text` can stand for `english`. Direction marks, joiners and soft
/// hyphens are for its translator to use; control characters are not, as the
/// interface marks places in a text with them.
pub(crate) fn allowed(text: &str, english: &str) -> bool {
    text.chars().all(|c| match c {
        '\n' | '\t' => true,
        // Only where the English text is made for a file.
        '\r' => english.contains('\r'),
        _ => !c.is_control() && c != OBJECT,
    })
}

/// Whether `name` is one line that reads as it is written. It is shown in
/// the question whether to trust the plugin, whose words it must not move.
pub(crate) fn is_plain_line(name: &str) -> bool {
    !name.chars().any(|c| is_hidden(c) && !joiner(c))
}

/// Joins or parts letters, which several scripts need inside a word.
fn joiner(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}')
}

/// Whether `c` is not seen as itself in a line of text: controls, line
/// breaks and tabs, characters that turn the text around or are not shown,
/// private use, and those not meant for text. For text made into a name, or
/// shown where nothing may be hidden.
pub fn is_hidden(c: char) -> bool {
    c.is_control()
        || joiner(c)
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
            // Interlinear marks, the object and replacement characters,
            // non-characters.
            | '\u{fff0}'..='\u{ffff}'
            | '\u{1d173}'..='\u{1d17a}'
            // Tags, further selectors, private use planes.
            | '\u{e0000}'..='\u{10ffff}')
        || (c as u32) & 0xfffe == 0xfffe
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_holds_no_marks_of_the_interface() {
        for c in [
            '\0', '\u{1}', '\u{2}', '\u{3}', '\r', '\u{1b}', '\u{1f}', '\u{7f}', '\u{85}',
            '\u{fffc}',
        ] {
            let text = format!("a{c}b");
            assert!(!allowed(&text, "a b"), "U+{:04X}", c as u32);
        }
        assert!(allowed("a\r\nb", "x\r\ny"));
        for text in [
            "Processen",
            "tab\tand\nline",
            "1\u{a0}000\u{202f}%",
            "Русский – «да»",
            "العَرَبِيَّة \u{200f}(Argus)\u{200f}",
            "می\u{200c}شود",
            "Prozess\u{ad}liste",
            "\u{2068}CPU\u{2069}",
            "日本語、한국어",
            "⚠\u{fe0f} 😀",
        ] {
            assert!(allowed(text, "a b"), "{text}");
        }
    }

    #[test]
    fn a_name_hides_nothing() {
        for c in [
            '\n',
            '\t',
            '\r',
            '\u{1b}',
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
            assert!(!is_plain_line(&format!("a{c}b")), "U+{:04X}", c as u32);
            assert!(is_hidden(c), "U+{:04X}", c as u32);
        }
        for name in [
            "Nederlands",
            "العَرَبِيَّة",
            "می\u{200c}شود",
            "https://contoso.example",
        ] {
            assert!(is_plain_line(name), "{name}");
        }
        assert!(is_hidden('\u{200d}'));
    }
}
