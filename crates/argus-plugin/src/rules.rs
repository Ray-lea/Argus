//! What a translation has to share with the English text it stands for.
use crate::{Note, Reason, chars};

/// The longest a text may be, whatever its English one is.
const MAX_TEXT: usize = 4096;

/// The English text a translation is checked against.
pub(crate) struct Source<'a> {
    /// The text, or a plural message's `other` form.
    pub(crate) english: &'a str,
    /// Every English form of a plural message; empty for any other text.
    pub(crate) forms: Vec<&'a str>,
    /// A form for one exact number ("one", "two", "zero") may write it out.
    pub(crate) may_spell_count: bool,
    pub(crate) word_list: bool,
}

/// Whether a text can be shown: one that cannot would lose what the host puts
/// into it, or show the marks that are to style it.
pub(crate) fn check(text: &str, source: &Source) -> Result<(), Reason> {
    let english = source.english;
    if text.len() > MAX_TEXT {
        return Err(Reason::TooLong);
    }
    if !chars::allowed(text, english) {
        return Err(Reason::Character);
    }
    if !placeholders_match(text, source) {
        return Err(Reason::Placeholders);
    }
    if !paired(text) || !same(tags(text), tags(english)) {
        return Err(Reason::Markup);
    }
    Ok(())
}

/// What a translator may want to look at again in a text that is shown.
pub(crate) fn notes(text: &str, source: &Source) -> impl Iterator<Item = Note> {
    let english = source.english;
    let breaks = |text: &str| text.bytes().filter(|b| *b == b'\n').count();
    let words = |text: &str| text.split_whitespace().count();
    [
        (breaks(text) > breaks(english)).then_some(Note::LineBreaks),
        identifiers(english)
            .any(|identifier| !text.contains(identifier))
            .then_some(Note::Identifier),
        (source.word_list && words(text) != words(english)).then_some(Note::WordCount),
    ]
    .into_iter()
    .flatten()
}

fn same<'a>(a: impl Iterator<Item = &'a str>, b: impl Iterator<Item = &'a str>) -> bool {
    let (mut a, mut b): (Vec<_>, Vec<_>) = (a.collect(), b.collect());
    a.sort_unstable();
    b.sort_unstable();
    a == b
}

fn placeholders_match(text: &str, source: &Source) -> bool {
    if source.forms.is_empty() {
        return same(placeholders(text), placeholders(source.english));
    }
    // English may leave a form's count out ("the process"), and so may a
    // translation, but only where the form stands for one number.
    let known: Vec<_> = source
        .forms
        .iter()
        .flat_map(|form| placeholders(form))
        .collect();
    placeholders(text).all(|name| known.contains(&name))
        && (source.may_spell_count
            || placeholders(source.english).all(|name| placeholders(text).any(|own| own == name)))
}

/// The names in `{name}`, repeated ones each time.
fn placeholders(text: &str) -> impl Iterator<Item = &str> {
    enclosed(text, '{', '}').filter(|name| is_word(name))
}

/// `b` and `/b` for `<b>` and `</b>`.
fn tags(text: &str) -> impl Iterator<Item = &str> {
    enclosed(text, '<', '>').filter(|tag| {
        let name = tag.strip_prefix('/').unwrap_or(tag);
        is_word(name) && name.as_bytes()[0].is_ascii_alphabetic()
    })
}

fn is_word(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// What stands between each `open` and the next `close`.
fn enclosed(text: &str, open: char, close: char) -> impl Iterator<Item = &str> {
    text.split(open)
        .skip(1)
        .filter_map(move |rest| rest.split_once(close).map(|(inner, _)| inner))
}

/// Whether every tag closes the one opened last.
fn paired(text: &str) -> bool {
    let mut open = Vec::new();
    for tag in tags(text) {
        match tag.strip_prefix('/') {
            None => open.push(tag),
            Some(name) if open.pop() == Some(name) => {}
            Some(_) => return false,
        }
    }
    open.is_empty()
}

/// Names in the English text that are code, not words, and stay as they are:
/// the rule of `technicalLiterals` in scripts/lib/locale-validation.mjs.
fn identifiers(english: &str) -> impl Iterator<Item = &str> {
    const WHOLE: [&str; 3] = [
        "before.debugger",
        "Program Files\\Argus Privileged\\setup",
        "HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\taskmgr.exe",
    ];
    const WORDS: [&str; 3] = ["Debugger", "UseFilter", "null"];
    const EXTENSIONS: [&str; 5] = [".exe", ".dll", ".sys", ".json", ".log"];
    let whole = WHOLE.into_iter().filter(|name| english.contains(name));
    let words = english
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
        .filter_map(|word| {
            if let Some(option) = word.strip_prefix("--") {
                let end = option
                    .find(|c: char| !c.is_ascii_lowercase() && c != '-')
                    .unwrap_or(option.len());
                let option = option[..end].trim_end_matches('-');
                return option
                    .starts_with(|c: char| c.is_ascii_lowercase())
                    .then(|| &word[..2 + option.len()]);
            }
            let word = word.trim_matches(['.', '-']);
            let file = word.rfind('.').is_some_and(|dot| {
                dot > 0
                    && EXTENSIONS
                        .iter()
                        .any(|end| word[dot..].eq_ignore_ascii_case(end))
            });
            (file || WORDS.contains(&word)).then_some(word)
        });
    whole.chain(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(english: &str) -> Source<'_> {
        Source {
            english,
            forms: Vec::new(),
            may_spell_count: false,
            word_list: false,
        }
    }

    fn refused(english: &str, text: &str) -> Option<Reason> {
        check(text, &plain(english)).err()
    }

    fn noted(english: &str, text: &str) -> Vec<Note> {
        assert_eq!(refused(english, text), None, "{text}");
        notes(text, &plain(english)).collect()
    }

    #[test]
    fn placeholders_stay_as_they_are() {
        let english = "End {name}? PID {pid}";
        assert_eq!(refused(english, "{pid}: {name} beëindigen?"), None);
        for text in [
            "{name} beëindigen?",
            "{name} {pid} {name}",
            "{name} {pid} {other}",
            "{Name} {pid}",
            "{name {pid}",
        ] {
            assert_eq!(refused(english, text), Some(Reason::Placeholders), "{text}");
        }
        // Not a placeholder, so nothing is put in its place.
        assert_eq!(refused(english, "{name} {pid} { x }"), None);
    }

    #[test]
    fn plural_forms_may_write_a_single_number_out() {
        let forms = |may_spell_count| Source {
            english: "{count} processes of {name}",
            forms: vec!["The process of {name}", "{count} processes of {name}"],
            may_spell_count,
            word_list: false,
        };
        let check = |text, may| check(text, &forms(may)).err();
        assert_eq!(check("één proces van {name}", true), None);
        assert_eq!(check("{count} processen van {name}", false), None);
        assert_eq!(
            check("processen van {name}", false),
            Some(Reason::Placeholders)
        );
        assert_eq!(check("{pid} van {name}", true), Some(Reason::Placeholders));
    }

    #[test]
    fn tags_keep_their_kinds_and_pair_up() {
        let english = "<b>Argus</b> is <link>free</link>";
        assert_eq!(
            refused(english, "<link>gratis</link> is <b>Argus</b>"),
            None
        );
        for text in [
            "Argus is gratis",
            "<b>Argus</b> is <link>gratis",
            "<b>Argus<link></b></link>",
            "</b>Argus<b> <link>x</link>",
            "<u>Argus</u> is <link>gratis</link>",
            "<b>a</b><b>b</b> <link>c</link>",
        ] {
            assert_eq!(refused(english, text), Some(Reason::Markup), "{text}");
        }
        assert_eq!(refused("less", "a < b, c > d"), None);
        assert_eq!(refused("less", "a <img> b"), Some(Reason::Markup));
    }

    #[test]
    fn a_text_has_a_largest_size_of_its_own() {
        assert_eq!(refused("CPU", &"x".repeat(MAX_TEXT)), None);
        assert_eq!(
            refused("CPU", &"x".repeat(MAX_TEXT + 1)),
            Some(Reason::TooLong)
        );
    }

    #[test]
    fn a_translator_decides_what_a_text_names() {
        for text in ["Zie https://contoso.example", "Mail iemand@contoso"] {
            assert_eq!(noted("See the website of Argus", text), [], "{text}");
        }
    }

    #[test]
    fn line_breaks_and_lost_identifiers_are_noted() {
        assert_eq!(noted("a\nb", "x\ny"), []);
        assert_eq!(noted("a\nb", "x\n\ny"), [Note::LineBreaks]);
        let path = "explorer.exe or a path";
        assert_eq!(noted(path, "explorer.exe of een pad"), []);
        assert_eq!(noted(path, "verkenner of een pad"), [Note::Identifier]);
        assert_eq!(
            noted("Start with --after-exit.", "Start\nmet --na"),
            [Note::LineBreaks, Note::Identifier]
        );
        assert_eq!(noted("The Debugger value", "De waarde Debugger"), []);
        assert_eq!(noted("The Debugger value", "De waarde"), [Note::Identifier]);
        assert_eq!(
            identifiers("See argus.log, --x-y; Foo.DLL. -- a.b null nullable").collect::<Vec<_>>(),
            ["argus.log", "--x-y", "Foo.DLL", "null"]
        );
    }

    #[test]
    fn a_word_list_of_another_length_is_noted() {
        let months = Source {
            word_list: true,
            ..plain("Jan Feb Mar")
        };
        assert_eq!(notes("jan. feb. mrt.", &months).next(), None);
        assert_eq!(check("jan. feb.", &months), Ok(()));
        assert_eq!(notes("jan. feb.", &months).next(), Some(Note::WordCount));
    }
}
