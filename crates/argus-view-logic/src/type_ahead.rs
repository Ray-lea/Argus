//! Typing a letter on a list selects the next row whose name begins with it,
//! going round, as the Windows Services console does (issue #250); a Chinese
//! name begins with the first letter of its pinyin.
use std::cmp::Ordering;

use argus_core::i18n::Locale;

use crate::collation;

/// The first character of each pinyin initial in the Chinese (pinyin)
/// collation, in its order: a character goes by the last one not after it.
/// No syllable begins with I, U or V.
const PINYIN_STARTS: [(char, &str); 23] = [
    ('A', "吖"),
    ('B', "八"),
    ('C', "嚓"),
    ('D', "咑"),
    ('E', "妸"),
    ('F', "发"),
    ('G', "旮"),
    ('H', "铪"),
    ('J', "丌"),
    ('K', "咔"),
    ('L', "垃"),
    ('M', "嘸"),
    ('N', "拏"),
    ('O', "噢"),
    ('P', "妑"),
    ('Q', "七"),
    ('R', "呥"),
    ('S', "仨"),
    ('T', "他"),
    ('W', "屲"),
    ('X', "夕"),
    ('Y', "丫"),
    ('Z', "帀"),
];

/// The letter or digit `name` begins with, upper case; for a Chinese
/// character, the initial of its pinyin, by the platform's collation.
pub fn initial(name: &str) -> Option<char> {
    initial_by(name, |a, b| {
        collation::key_for(&Locale::ZhCn, a).cmp(&collation::key_for(&Locale::ZhCn, b))
    })
}

/// `initial`, comparing characters in the pinyin order with `compare`.
fn initial_by(name: &str, compare: impl Fn(&str, &str) -> Ordering) -> Option<char> {
    let first = name.trim_start().chars().next()?;
    if first.is_ascii_alphanumeric() {
        return Some(first.to_ascii_uppercase());
    }
    if !is_han(first) {
        return None;
    }
    let first = first.to_string();
    PINYIN_STARTS
        .iter()
        .rev()
        .find(|(_, start)| compare(start, &first) != Ordering::Greater)
        .map(|(letter, _)| *letter)
}

/// A CJK unified or compatibility ideograph.
fn is_han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}')
}

/// The place of the first of `initials` (each row's, `initial`) after
/// `selected` that is `typed`, going round to the top; from the top without
/// a selection. The selected row itself comes last: typing its letter again
/// where it is the only one keeps it.
pub fn next_match(
    initials: &[Option<char>],
    selected: Option<usize>,
    typed: char,
) -> Option<usize> {
    let typed = typed.to_ascii_uppercase();
    let count = initials.len();
    let start = selected.map_or(0, |index| index + 1);
    (0..count)
        .map(|step| (start + step) % count)
        .find(|&index| initials[index] == Some(typed))
}

#[cfg(test)]
mod tests {
    use super::{PINYIN_STARTS, initial_by, next_match};
    use std::cmp::Ordering;

    /// A stand-in for the pinyin collation: the boundary characters in
    /// their order, and a few others placed among them.
    fn pinyin(a: &str, b: &str) -> Ordering {
        let rank = |text: &str| {
            let placed = [
                ("网", 'W'),
                ("安", 'A'),
                ("组", 'Z'),
                ("诊", 'Z'),
                ("后", 'H'),
            ];
            let start = |letter: char| {
                PINYIN_STARTS
                    .iter()
                    .position(|(l, _)| *l == letter)
                    .unwrap()
            };
            match placed.iter().find(|(c, _)| *c == text) {
                // After its initial's first character.
                Some((_, letter)) => start(*letter) * 2 + 1,
                None => PINYIN_STARTS.iter().position(|(_, c)| *c == text).unwrap() * 2,
            }
        };
        rank(a).cmp(&rank(b))
    }

    #[test]
    fn names_begin_with_their_letter_or_their_pinyin() {
        assert_eq!(initial_by("Network Setup Service", pinyin), Some('N'));
        assert_eq!(initial_by("  wuauserv", pinyin), Some('W'));
        assert_eq!(initial_by("3D Vision", pinyin), Some('3'));
        assert_eq!(initial_by("网络连接", pinyin), Some('W'));
        assert_eq!(initial_by("安全中心", pinyin), Some('A'));
        assert_eq!(initial_by("诊断策略服务", pinyin), Some('Z'));
        assert_eq!(initial_by("后台智能传送服务", pinyin), Some('H'));
        // A boundary character goes by its own initial.
        assert_eq!(initial_by("八", pinyin), Some('B'));
        assert_eq!(initial_by(".NET Runtime", pinyin), None);
        assert_eq!(initial_by("", pinyin), None);
    }

    #[test]
    fn a_letter_steps_through_its_rows_and_goes_round() {
        let rows = [Some('A'), Some('N'), Some('B'), Some('N'), None, Some('N')];
        assert_eq!(next_match(&rows, None, 'n'), Some(1));
        assert_eq!(next_match(&rows, Some(1), 'n'), Some(3));
        assert_eq!(next_match(&rows, Some(3), 'N'), Some(5));
        assert_eq!(next_match(&rows, Some(5), 'n'), Some(1));
        // From elsewhere, the next one after it.
        assert_eq!(next_match(&rows, Some(2), 'n'), Some(3));
        // The only one stays; none at all, nothing.
        assert_eq!(next_match(&rows, Some(0), 'a'), Some(0));
        assert_eq!(next_match(&rows, Some(0), 'z'), None);
        assert_eq!(next_match(&[], None, 'a'), None);
    }
}
