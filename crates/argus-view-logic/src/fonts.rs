//! The font families the user chose for the interface and for monospaced
//! text (`fontFamily`, `monoFontFamily`): what a saved value means, how the
//! list of installed families is searched, and which families stand in for
//! the characters a family lacks.
//!
//! A family is saved by the name the system lists it under in English (or
//! its only name), so that it still resolves after the Windows display
//! language changes; the list shows it in the interface language.
use argus_core::i18n::Locale;
use serde_json::Value;
use std::cmp::Ordering;

/// Which of the two families a choice is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontRole {
    /// Every interface text: labels, figures, titles and hints.
    Interface,
    /// Paths, command lines, addresses and ports.
    Mono,
}

impl FontRole {
    pub const ALL: [FontRole; 2] = [FontRole::Interface, FontRole::Mono];

    /// The preference the family is saved under.
    pub const fn key(self) -> &'static str {
        match self {
            FontRole::Interface => "fontFamily",
            FontRole::Mono => "monoFontFamily",
        }
    }

    /// The role whose preference is `key`.
    pub fn of_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.key() == key)
    }

    /// The name of the role in dialog arguments and control identifiers.
    pub const fn as_str(self) -> &'static str {
        match self {
            FontRole::Interface => "interface",
            FontRole::Mono => "mono",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.as_str() == name)
    }

    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Family names longer than this are no family's: DirectWrite has no limit,
/// but installed families keep to a few dozen characters.
const LONGEST_NAME: usize = 256;

/// The family a saved value names, or `None` for the default: anything but
/// a non-empty name of printable characters (a value written by hand or by
/// another version) reads as the default.
pub fn saved(value: &Value) -> Option<String> {
    let name = value.as_str()?.trim();
    (!name.is_empty()
        && name.chars().count() <= LONGEST_NAME
        && !name.chars().any(char::is_control))
    .then(|| name.to_owned())
}

/// An installed family, as the font choice lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Family {
    /// What is saved and asked of the text system: the English name, or the
    /// family's only one.
    pub name: String,
    /// The name in the interface language, where the family has one.
    pub shown: String,
    /// Every letter and digit has the same advance: declared fixed-pitch, or
    /// its narrow and wide Latin letters measure alike (as in fonts that pair
    /// Latin with double-width CJK characters, which are not declared so).
    pub monospaced: bool,
    /// Has the characters the interface language writes beyond basic Latin
    /// (`script_sample`); the rest come from the fallback families.
    pub covers: bool,
}

impl Family {
    /// Whether `query` finds the family: a part of either name, ignoring
    /// case and spaces ("yahei" finds "Microsoft YaHei UI").
    pub fn matches(&self, query: &str) -> bool {
        let query = folded(query);
        query.is_empty()
            || folded(&self.name).contains(&query)
            || folded(&self.shown).contains(&query)
    }
}

fn folded(text: &str) -> String {
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    crate::search_fold::fold(&compact)
}

/// Sorts families by the name shown, with `compare` (the interface
/// language's collation), then by saved name; drops a second family listed
/// under a saved name already taken.
pub fn sort(families: &mut Vec<Family>, compare: impl Fn(&str, &str) -> Ordering) {
    families.sort_by(|a, b| compare(&a.shown, &b.shown).then_with(|| a.name.cmp(&b.name)));
    let mut seen = std::collections::HashSet::new();
    families.retain(|family| seen.insert(family.name.to_lowercase()));
}

/// The listed family `name` is, by its saved name or the name shown, in any
/// case: the text system matches family names that way, so a name typed or
/// saved in another case is the same family.
pub fn listed<'a>(families: &'a [Family], name: &str) -> Option<&'a Family> {
    families
        .iter()
        .find(|family| family.name == name)
        .or_else(|| {
            let name = name.to_lowercase();
            families.iter().find(|family| {
                family.name.to_lowercase() == name || family.shown.to_lowercase() == name
            })
        })
}

/// The families the font choice offers for `role`: all for the interface,
/// the monospaced ones for monospaced text, with `current` (the saved
/// choice) kept either way; those `query` finds.
pub fn offered<'a>(
    families: &'a [Family],
    role: FontRole,
    current: Option<&str>,
    query: &str,
) -> Vec<&'a Family> {
    families
        .iter()
        .filter(|family| {
            role == FontRole::Interface
                || family.monospaced
                || current.is_some_and(|current| family.name.eq_ignore_ascii_case(current))
        })
        .filter(|family| family.matches(query))
        .collect()
}

/// The families that stand in for the characters `family` lacks, in order:
/// those after it in its theme list `list` (all of them when the family is
/// not in the list, as one the user chose), then the interface language's
/// `script` families. A family in both lists keeps its place in `script`,
/// which orders the CJK families by language.
pub fn fallbacks(family: &str, list: &[&str], script: &[&str]) -> Vec<String> {
    let rest = match list.iter().position(|name| *name == family) {
        Some(at) => &list[at + 1..],
        None => list,
    };
    let mut out: Vec<String> = Vec::new();
    for name in rest
        .iter()
        .filter(|name| !script.contains(name))
        .chain(script)
    {
        if *name != family && !out.iter().any(|kept| kept == name) {
            out.push((*name).to_owned());
        }
    }
    out
}

/// Characters the interface language writes beyond basic Latin, which a
/// family must have to show the interface's text in its own face. Simplified
/// and traditional Chinese each take forms the other (and Japanese) lacks.
/// Characters to look up, never shown: not catalog text.
pub fn script_sample(locale: Locale) -> &'static str {
    match locale {
        Locale::ZhCn => "进程设置简体", // i18n-ignore
        Locale::ZhTw => "處理設定繁體", // i18n-ignore
        Locale::JaJp => "あア設定",     // i18n-ignore
        Locale::KoKr => "한글설정",
        Locale::RuRu => "ЖжЯяЁё",
        Locale::HeIl => "אבגשת",
        Locale::UkUa => "ІіЇїЄєҐґ",
        Locale::ArSa => "عربيةءآأؤئ",
        Locale::LtLt => "ĄąČčĘęĖėĮįŠšŲųŪūŽž",
        Locale::DeDe => "ÄÖÜäöüß",
        Locale::FrFr => "éèêàçœ",
        Locale::TrTr => "çğıİöşü",
        Locale::PtBr => "ãõçáéíóúâêôà",
        Locale::ItIt => "àèéìòóù",
        Locale::EsEs => "ñáéíóú¿¡",
        Locale::EnUs => "",
    }
}

/// The same for the texts on screen, a language plugin's among them.
pub fn shown_sample() -> String {
    argus_core::i18n::overlay().map_or_else(
        || script_sample(argus_core::i18n::locale()).to_owned(),
        |overlay| overlay.letters(12),
    )
}

/// Basic Latin letters and digits: a family without them (symbol, icon and
/// single-script fonts) cannot show the interface, whose figures, units and
/// names are written in them in every language.
pub const LATIN_SAMPLE: &str = "AZaz09";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn family(name: &str, shown: &str, monospaced: bool) -> Family {
        Family {
            name: name.into(),
            shown: shown.into(),
            monospaced,
            covers: true,
        }
    }

    #[test]
    fn roles_round_trip_their_keys_and_names() {
        for role in FontRole::ALL {
            assert_eq!(FontRole::of_key(role.key()), Some(role));
            assert_eq!(FontRole::named(role.as_str()), Some(role));
        }
        assert_eq!(FontRole::of_key("fontSize"), None);
        assert_eq!(FontRole::Interface.index(), 0);
        assert_eq!(FontRole::Mono.index(), 1);
    }

    #[test]
    fn saved_values_name_a_family_or_the_default() {
        assert_eq!(saved(&json!("Inter")), Some("Inter".into()));
        assert_eq!(
            saved(&json!("  Microsoft YaHei UI ")),
            Some("Microsoft YaHei UI".into())
        );
        assert_eq!(saved(&json!("微软雅黑")), Some("微软雅黑".into()));
        assert_eq!(saved(&json!("")), None);
        assert_eq!(saved(&json!("   ")), None);
        assert_eq!(saved(&Value::Null), None);
        assert_eq!(saved(&json!(13)), None);
        assert_eq!(saved(&json!(["Inter"])), None);
        assert_eq!(saved(&json!("Bad\nName")), None);
        assert_eq!(
            saved(&json!("x".repeat(LONGEST_NAME))),
            Some("x".repeat(LONGEST_NAME))
        );
        assert_eq!(saved(&json!("x".repeat(LONGEST_NAME + 1))), None);
    }

    #[test]
    fn queries_match_either_name_without_case_or_spaces() {
        let yahei = family("Microsoft YaHei UI", "微软雅黑 UI", false);
        assert!(yahei.matches(""));
        assert!(yahei.matches("yahei"));
        assert!(yahei.matches("YAHEI ui"));
        assert!(yahei.matches("雅黑"));
        assert!(!yahei.matches("consolas"));
    }

    #[test]
    fn listed_families_match_names_in_any_case() {
        let families = [
            family("Consolas", "Consolas", true),
            family("Microsoft YaHei", "微软雅黑", false),
        ];
        assert_eq!(listed(&families, "Consolas").unwrap().name, "Consolas");
        assert_eq!(listed(&families, "consolas").unwrap().name, "Consolas");
        assert_eq!(
            listed(&families, "微软雅黑").unwrap().name,
            "Microsoft YaHei"
        );
        assert!(listed(&families, "Contoso Sans").is_none());
    }

    #[test]
    fn sorting_follows_the_names_shown_and_drops_duplicates() {
        let mut families = vec![
            family("Segoe UI", "Segoe UI", false),
            family("Arial", "Arial", false),
            family("arial", "Arial", false),
            family("Consolas", "Consolas", true),
        ];
        sort(&mut families, |a, b| a.cmp(b));
        let names: Vec<_> = families.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Arial", "Consolas", "Segoe UI"]);
    }

    #[test]
    fn the_monospaced_choice_offers_monospaced_families_and_the_current_one() {
        let families = [
            family("Arial", "Arial", false),
            family("Consolas", "Consolas", true),
            family("Cascadia Mono", "Cascadia Mono", true),
        ];
        let names =
            |offered: Vec<&Family>| offered.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
        assert_eq!(
            names(offered(&families, FontRole::Interface, None, "")).len(),
            3
        );
        assert_eq!(
            names(offered(&families, FontRole::Mono, None, "")),
            ["Consolas", "Cascadia Mono"]
        );
        assert_eq!(
            names(offered(&families, FontRole::Mono, Some("arial"), "")),
            ["Arial", "Consolas", "Cascadia Mono"]
        );
        assert_eq!(
            names(offered(&families, FontRole::Mono, None, "casc")),
            ["Cascadia Mono"]
        );
    }

    /// The theme's own families fall back as before: past the family in use,
    /// with Microsoft YaHei UI where the language puts it.
    #[test]
    fn theme_families_fall_back_to_the_rest_of_their_list() {
        let sans = ["Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI"];
        let chinese = [
            "Microsoft YaHei UI",
            "Yu Gothic UI",
            "Meiryo",
            "Segoe UI Symbol",
        ];
        let japanese = [
            "Yu Gothic UI",
            "Meiryo UI",
            "Meiryo",
            "Microsoft YaHei UI",
            "Segoe UI Symbol",
        ];
        assert_eq!(
            fallbacks("Segoe UI Variable Text", &sans, &chinese),
            [
                "Segoe UI",
                "Microsoft YaHei UI",
                "Yu Gothic UI",
                "Meiryo",
                "Segoe UI Symbol"
            ]
        );
        assert_eq!(
            fallbacks("Segoe UI", &sans, &japanese),
            [
                "Yu Gothic UI",
                "Meiryo UI",
                "Meiryo",
                "Microsoft YaHei UI",
                "Segoe UI Symbol"
            ]
        );
    }

    /// A chosen family falls back to the whole theme list, so that the
    /// letters it lacks are drawn in the interface's own face before a CJK
    /// one; a CJK family chosen does not fall back to itself.
    #[test]
    fn chosen_families_fall_back_to_the_whole_theme_list() {
        let sans = ["Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI"];
        let chinese = [
            "Microsoft YaHei UI",
            "Yu Gothic UI",
            "Meiryo",
            "Segoe UI Symbol",
        ];
        assert_eq!(
            fallbacks("Inter", &sans, &chinese),
            [
                "Segoe UI Variable Text",
                "Segoe UI",
                "Microsoft YaHei UI",
                "Yu Gothic UI",
                "Meiryo",
                "Segoe UI Symbol"
            ]
        );
        assert_eq!(
            fallbacks("Microsoft YaHei UI", &sans, &chinese),
            ["Yu Gothic UI", "Meiryo", "Segoe UI Symbol"]
        );
    }

    #[test]
    fn every_language_but_english_has_characters_to_check() {
        for locale in Locale::ALL {
            assert_eq!(script_sample(locale).is_empty(), locale == Locale::EnUs);
        }
    }
}
