//! Typing a letter on a list selects the next row whose name begins with it,
//! going round, as the Windows Services console does (issue #250); a Chinese
//! name begins with the first letter of its pinyin.
use std::cmp::Ordering;

use argus_core::i18n::Locale;

use crate::collation;

/// The pinyin initials, and the first character of each in the Chinese
/// (pinyin) collation, in its order: a character goes by the last one not
/// after it. No syllable begins with I, U or V. Collation data, not text.
const PINYIN_INITIALS: &str = "ABCDEFGHJKLMNOPQRSTWXYZ";
const PINYIN_STARTS: &str = "吖八嚓咑妸发旮铪丌咔垃嘸拏噢妑七呥仨他屲夕丫帀"; // i18n-ignore

/// The letter or digit `name` begins with, upper case; for a Chinese
/// character, the initial of its pinyin, by the platform's collation.
pub fn initial(name: &str) -> Option<char> {
    initial_by(name, |a, b| {
        collation::key_for(Locale::ZhCn.tag(), a).cmp(&collation::key_for(Locale::ZhCn.tag(), b))
    })
}

/// `initial`, comparing characters in the pinyin order with `compare`.
fn initial_by(name: &str, compare: impl Fn(&str, &str) -> Ordering) -> Option<char> {
    let first = name.trim_start().chars().next()?;
    if !is_han(first) {
        return first.is_alphanumeric().then(|| upper(first));
    }
    let first = first.to_string();
    let starts = PINYIN_INITIALS
        .chars()
        .zip(PINYIN_STARTS.chars())
        .collect::<Vec<_>>();
    starts
        .iter()
        .rev()
        .find(|(_, start)| compare(&start.to_string(), &first) != Ordering::Greater)
        .map(|(letter, _)| *letter)
}

/// `c` in upper case, with the Turkish `İ` as a plain `I`: like the search
/// boxes (`search_fold`), a letter key takes the four Turkish forms as one.
fn upper(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some('İ'), None) => 'I',
        (Some(upper), None) => upper,
        // `ß` and the like have no single capital.
        _ => c,
    }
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
    let typed = upper(typed);
    let count = initials.len();
    let start = selected.map_or(0, |index| index + 1);
    (0..count)
        .map(|step| (start + step) % count)
        .find(|&index| initials[index] == Some(typed))
}

#[cfg(test)]
mod tests {
    use super::{PINYIN_INITIALS, PINYIN_STARTS, initial_by, next_match};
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
            let start = |letter: char| PINYIN_INITIALS.find(letter).unwrap();
            match placed.iter().find(|(c, _)| *c == text) {
                // After its initial's first character.
                Some((_, letter)) => start(*letter) * 2 + 1,
                None => {
                    PINYIN_STARTS
                        .chars()
                        .position(|c| c.to_string() == text)
                        .unwrap()
                        * 2
                }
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

    #[test]
    fn letters_beyond_a_to_z_find_their_rows() {
        let names = [
            "Çalışma Klasörleri",
            "Ödeme ve NFC/SE Yöneticisi",
            "Şifreleme Hizmetleri",
            "Журнал событий Windows",
            "Überwachung",
            "Sunucu",
        ];
        let rows = names.map(|name| initial_by(name, pinyin));
        for (index, typed) in ['ç', 'ö', 'ş', 'ж', 'ü', 's'].into_iter().enumerate() {
            assert_eq!(next_match(&rows, None, typed), Some(index), "{typed}");
            // With Shift or Caps Lock.
            let upper = typed.to_uppercase().next().unwrap();
            assert_eq!(next_match(&rows, None, upper), Some(index), "{upper}");
        }
    }

    #[test]
    fn either_turkish_i_finds_names_with_any_of_the_four() {
        let rows = ["İş İstasyonu", "Isı", "Intel", "ince"].map(|name| initial_by(name, pinyin));
        for typed in ['i', 'ı', 'I', 'İ'] {
            assert_eq!(next_match(&rows, None, typed), Some(0), "{typed}");
            assert_eq!(next_match(&rows, Some(0), typed), Some(1), "{typed}");
            assert_eq!(next_match(&rows, Some(1), typed), Some(2), "{typed}");
            assert_eq!(next_match(&rows, Some(2), typed), Some(3), "{typed}");
        }
    }
}
