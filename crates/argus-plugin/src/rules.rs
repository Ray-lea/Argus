//! What a translation has to share with the English text it stands for.
use crate::{Reason, Script, chars};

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

pub(crate) fn check(text: &str, source: &Source, script: Script) -> Result<(), Reason> {
    let english = source.english;
    if text.len() > MAX_TEXT || text.len() > english.len() * 4 + 64 {
        return Err(Reason::TooLong);
    }
    if !chars::allowed(text, script) {
        return Err(Reason::Character);
    }
    if !placeholders_match(text, source) {
        return Err(Reason::Placeholders);
    }
    if !paired(text) || !same(tags(text), tags(english)) {
        return Err(Reason::Markup);
    }
    let breaks = |text: &str| text.bytes().filter(|b| *b == b'\n').count();
    if breaks(text) > breaks(english) {
        return Err(Reason::LineBreaks);
    }
    if adds_address(text, english) {
        return Err(Reason::Address);
    }
    if identifiers(english).any(|identifier| !text.contains(identifier)) {
        return Err(Reason::Identifier);
    }
    if source.word_list && text.split_whitespace().count() != english.split_whitespace().count() {
        return Err(Reason::WordCount);
    }
    Ok(())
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

/// Top-level domains that make `name.tld` read as an address. Not all there
/// are: a translation holds no link, so this only keeps it from naming a
/// site a reader might go to.
const DOMAINS: &[&str] = &[
    "com", "net", "org", "io", "dev", "app", "info", "biz", "xyz", "top", "site", "online",
    "store", "shop", "club", "pro", "live", "link", "click", "win", "tech", "cloud", "page", "me",
    "gg", "cc", "ai", "tv", "sh", "ly", "gl", "co", "us", "uk", "eu", "de", "fr", "nl", "be", "ch",
    "at", "it", "es", "pt", "pl", "cz", "sk", "se", "no", "fi", "dk", "ru", "su", "ua", "by", "kz",
    "tr", "ir", "il", "in", "cn", "hk", "tw", "jp", "kr", "vn", "th", "id", "my", "sg", "ph", "br",
    "ar", "mx", "au", "nz", "za", "ws", "pw", "рф", "中国", "公司",
];

fn has_scheme(text: &str) -> bool {
    text.contains("://")
        || text.contains('.')
            && text
                .as_bytes()
                .windows(4)
                .any(|window| window.eq_ignore_ascii_case(b"www."))
}

pub(crate) fn has_address(text: &str) -> bool {
    has_scheme(text) || mails(text) > 0 || domains(text).next().is_some()
}

fn adds_address(text: &str, english: &str) -> bool {
    has_scheme(text) && !has_scheme(english)
        || mails(text) > mails(english)
        || domains(text).any(|domain| !domains(english).any(|known| known == domain))
}

/// `someone@somewhere`.
fn mails(text: &str) -> usize {
    text.match_indices('@')
        .filter(|(at, _)| {
            text[..*at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
                && text[at + 1..]
                    .chars()
                    .next()
                    .is_some_and(char::is_alphanumeric)
        })
        .count()
}

/// Every `name.tld` in lower case. In a language written without spaces the
/// words before an address run into it, so a name is taken as far back as
/// its ASCII letters go, and as `?` where there are none.
fn domains(text: &str) -> impl Iterator<Item = String> {
    text.char_indices()
        .filter(|(_, c)| matches!(c, '.' | '\u{ff0e}'))
        .filter_map(|(at, dot)| {
            let after = &text[at + dot.len_utf8()..];
            // The words after an address run into it as well.
            let ascii = after.starts_with(|c: char| c.is_ascii());
            let end = after
                .find(|c: char| !c.is_alphanumeric() && c != '-' || ascii && !c.is_ascii())
                .unwrap_or(after.len());
            let tld = &after[..end];
            // A sentence that starts right after a full stop has a capital.
            let cased = tld.chars().all(char::is_lowercase)
                || tld.chars().all(char::is_uppercase)
                || !tld.is_ascii() && tld.chars().all(char::is_alphabetic);
            let lower = tld.to_lowercase();
            if !(lower.starts_with("xn--") || cased && DOMAINS.contains(&lower.as_str())) {
                return None;
            }
            let before = &text[..at];
            let start = before
                .char_indices()
                .rev()
                .take_while(|(_, c)| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
                .last()
                .map_or(at, |(start, _)| start);
            let name = before[start..]
                .trim_start_matches(['-', '.'])
                .to_lowercase();
            if name.is_empty() {
                // ".NET" stands for itself; "例.com" is a name.
                return before
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric)
                    .then(|| format!("?.{lower}"));
            }
            Some(format!("{name}.{lower}"))
        })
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
        check(text, &plain(english), Script::Latin).err()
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
        let check = |text, may| check(text, &forms(may), Script::Latin).err();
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
    fn size_and_lines_follow_the_english_text() {
        assert_eq!(refused("CPU", &"x".repeat(3 * 4 + 64)), None);
        assert_eq!(
            refused("CPU", &"x".repeat(3 * 4 + 65)),
            Some(Reason::TooLong)
        );
        assert_eq!(
            refused(&"y ".repeat(3000), &"x ".repeat(2049)),
            Some(Reason::TooLong)
        );
        assert_eq!(refused("a\nb", "x\ny"), None);
        assert_eq!(refused("a\nb", "x\n\ny"), Some(Reason::LineBreaks));
    }

    #[test]
    fn no_address_is_added() {
        for text in [
            "Zie https://contoso.example",
            "Zie WWW.contoso",
            "Zie contoso.com",
            "Zie contoso.COM!",
            "Zie sub.contoso.co.uk",
            "请打开contoso.com",
            "Zie contoso\u{ff0e}com",
            "Zie компания.рф",
            "Zie 例.com",
            "Zie xn--fsq.xn--0zwm56d",
            "Mail iemand@contoso",
        ] {
            assert_eq!(
                refused("See the website of Argus", text),
                Some(Reason::Address),
                "{text}"
            );
        }
        for text in [
            "Klaar.De rest volgt",
            "Bijv. dit, enz.",
            "Versie 1.2.3",
            "Voor .NET",
            "a.b.c",
            "12 @ 3 GHz",
        ] {
            assert_eq!(refused("See the website of Argus", text), None, "{text}");
        }
        let english = "Get it from argustask.com";
        assert_eq!(refused(english, "从argustask.com获取"), None);
        assert_eq!(
            refused(english, "从argus-task.com获取"),
            Some(Reason::Address)
        );
        assert_eq!(
            refused(english, "从argustask.com.cn获取"),
            Some(Reason::Address)
        );
    }

    #[test]
    fn identifiers_stay_in_the_text() {
        assert_eq!(
            refused("explorer.exe or a path", "explorer.exe of een pad"),
            None
        );
        assert_eq!(
            refused("explorer.exe or a path", "verkenner of een pad"),
            Some(Reason::Identifier)
        );
        assert_eq!(
            refused("Start with --after-exit.", "Start met --na"),
            Some(Reason::Identifier)
        );
        assert_eq!(refused("The Debugger value", "De waarde Debugger"), None);
        assert_eq!(
            refused("The Debugger value", "De waarde"),
            Some(Reason::Identifier)
        );
        assert_eq!(
            identifiers("See argus.log, --x-y; Foo.DLL. -- a.b null nullable").collect::<Vec<_>>(),
            ["argus.log", "--x-y", "Foo.DLL", "null"]
        );
    }

    #[test]
    fn a_word_list_keeps_its_length() {
        let months = Source {
            word_list: true,
            ..plain("Jan Feb Mar")
        };
        assert_eq!(check("jan. feb. mrt.", &months, Script::Latin), Ok(()));
        assert_eq!(
            check("jan. feb.", &months, Script::Latin),
            Err(Reason::WordCount)
        );
    }
}
