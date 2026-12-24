//! The plural rules against ICU's, for every language the table names and
//! some it does not (tests/plurals.txt).
use argus_plugin::PluralRule;

#[test]
fn every_language_picks_the_form_icu_does() {
    let text = include_str!("plurals.txt");
    let mut lines = text.lines().filter(|line| !line.starts_with('#'));
    let numbers: Vec<_> = lines.next().unwrap().split(' ').skip(1).collect();
    let letter = |form: &str| match form {
        "other" => 'x',
        form => form.chars().next().unwrap(),
    };
    let mut wrong = Vec::new();
    let mut languages = 0;
    for line in lines {
        let mut parts = line.split(' ');
        let (language, expected, forms) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap(),
        );
        assert_eq!(expected.len(), numbers.len(), "{language}");
        let rule = PluralRule::of(language);
        for (number, expected) in numbers.iter().zip(expected.chars()) {
            let form = rule.form(number);
            if letter(form) != expected {
                wrong.push(format!("{language} {number}: {form}, ICU {expected}"));
            }
            assert!(rule.forms().contains(&form), "{language} {number}: {form}");
        }
        let mut own: Vec<_> = rule.forms().iter().map(|form| letter(form)).collect();
        own.sort_unstable();
        if own.into_iter().collect::<String>() != forms {
            wrong.push(format!("{language}: forms {:?}, ICU {forms}", rule.forms()));
        }
        languages += 1;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(languages > 100);
}

#[test]
fn signs_and_other_text_do_not_break_the_choice() {
    let polish = PluralRule::of("pl");
    assert_eq!(polish.form("-22"), "few");
    for count in [
        "",
        "-",
        ".",
        "1.",
        "1,5",
        "1 021",
        "NaN",
        "inf",
        "1e3",
        "99999999999999999999999",
    ] {
        // "1." is 1; the rest are no numbers this table reads.
        let form = polish.form(count);
        assert!(polish.forms().contains(&form), "{count}");
        if count != "1." {
            assert_eq!(form, "other", "{count}");
        }
    }
    assert_eq!(PluralRule::of("tlh").form("1"), "other");
}
