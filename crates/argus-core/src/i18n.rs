//! User-facing text of the native layers (tray, errors, service messages),
//! looked up by key in `locales/<locale>/native.json`, the same catalogs the
//! UI's are kept beside. See `docs/development/i18n.md`.
//!
//! The locale is process-wide. It starts as the one a parent process passed in
//! [`ENV`] (helpers the GUI starts), otherwise the Windows display language;
//! the GUI host then applies the user's choice. The privileged service and the
//! elevated helpers never see that choice and keep the display language.
//!
//! The GUI host can lay a language plugin's texts over the catalogs
//! ([`Overlay`]). Text looked up for a named locale ([`text_in`], [`texts`])
//! never comes from there.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use arc_swap::ArcSwapOption;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Locale {
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "zh-TW")]
    ZhTw,
    #[serde(rename = "en-US")]
    EnUs,
    #[serde(rename = "es-ES")]
    EsEs,
    #[serde(rename = "de-DE")]
    DeDe,
    #[serde(rename = "ja-JP")]
    JaJp,
    #[serde(rename = "ko-KR")]
    KoKr,
    #[serde(rename = "fr-FR")]
    FrFr,
    #[serde(rename = "ru-RU")]
    RuRu,
    #[serde(rename = "tr-TR")]
    TrTr,
    #[serde(rename = "pt-BR")]
    PtBr,
    #[serde(rename = "it-IT")]
    ItIt,
    #[serde(rename = "he-IL")]
    HeIl,
    #[serde(rename = "uk-UA")]
    UkUa,
    #[serde(rename = "ar-SA")]
    ArSa,
}

impl Locale {
    /// The catalog every other one is translated from, and the fallback for a
    /// missing key.
    pub const SOURCE: Locale = Locale::ZhCn;
    pub const ALL: [Locale; 15] = [
        Self::ZhCn,
        Self::ZhTw,
        Self::EnUs,
        Self::EsEs,
        Self::DeDe,
        Self::JaJp,
        Self::KoKr,
        Self::FrFr,
        Self::RuRu,
        Self::TrTr,
        Self::PtBr,
        Self::ItIt,
        Self::HeIl,
        Self::UkUa,
        Self::ArSa,
    ];

    pub fn tag(self) -> &'static str {
        match self {
            Locale::ZhCn => "zh-CN",
            Locale::ZhTw => "zh-TW",
            Locale::EnUs => "en-US",
            Locale::EsEs => "es-ES",
            Locale::DeDe => "de-DE",
            Locale::JaJp => "ja-JP",
            Locale::KoKr => "ko-KR",
            Locale::FrFr => "fr-FR",
            Locale::RuRu => "ru-RU",
            Locale::TrTr => "tr-TR",
            Locale::PtBr => "pt-BR",
            Locale::ItIt => "it-IT",
            Locale::HeIl => "he-IL",
            Locale::UkUa => "uk-UA",
            Locale::ArSa => "ar-SA",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Locale> {
        let mut parts = tag.trim().split(['-', '_']);
        let language = parts.next()?;
        if language.eq_ignore_ascii_case("zh") {
            let subtags: Vec<_> = parts.take_while(|part| part.len() > 1).collect();
            // An explicit script takes precedence over the region.
            for part in &subtags {
                if part.eq_ignore_ascii_case("Hant") || part.eq_ignore_ascii_case("CHT") {
                    return Some(Self::ZhTw);
                }
                if part.eq_ignore_ascii_case("Hans") || part.eq_ignore_ascii_case("CHS") {
                    return Some(Self::ZhCn);
                }
            }
            return Some(
                if subtags.iter().any(|part| {
                    ["TW", "HK", "MO"]
                        .iter()
                        .any(|region| part.eq_ignore_ascii_case(region))
                }) {
                    Self::ZhTw
                } else {
                    Self::ZhCn
                },
            );
        }
        Self::ALL
            .into_iter()
            .find(|locale| locale.tag()[..2].eq_ignore_ascii_case(language))
    }

    /// Regional variants share a catalog; Windows LANGIDs encode the primary
    /// language in their low ten bits (including Spanish's multiple LCIDs).
    pub fn from_langid(id: u16) -> Option<Self> {
        match id & 0x3ff {
            0x04 => Some(match id >> 10 {
                0x01 | 0x03 | 0x05 | 0x1f => Self::ZhTw,
                _ => Self::ZhCn,
            }),
            0x09 => Some(Self::EnUs),
            0x0a => Some(Self::EsEs),
            0x07 => Some(Self::DeDe),
            0x11 => Some(Self::JaJp),
            0x12 => Some(Self::KoKr),
            0x0c => Some(Self::FrFr),
            0x19 => Some(Self::RuRu),
            0x1f => Some(Self::TrTr),
            0x16 => Some(Self::PtBr),
            0x10 => Some(Self::ItIt),
            0x0d => Some(Self::HeIl),
            0x22 => Some(Self::UkUa),
            0x01 => Some(Self::ArSa),
            _ => None,
        }
    }

    /// The display language, then the user's ordered fallback languages.
    /// Regional formatting and the keyboard layout do not select UI text.
    #[cfg(windows)]
    pub fn system() -> Locale {
        use windows::Win32::Globalization::{
            GetUserDefaultUILanguage, GetUserPreferredUILanguages, MUI_LANGUAGE_NAME,
        };
        use windows::core::PWSTR;
        if let Some(locale) = Self::from_langid(unsafe { GetUserDefaultUILanguage() }) {
            return locale;
        }
        let (mut count, mut size) = (0, 0);
        unsafe {
            if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut size).is_ok()
                && size > 0
                && size <= 65536
            {
                let mut buffer = vec![0u16; size as usize];
                if GetUserPreferredUILanguages(
                    MUI_LANGUAGE_NAME,
                    &mut count,
                    Some(PWSTR(buffer.as_mut_ptr())),
                    &mut size,
                )
                .is_ok()
                {
                    for tag in buffer.split(|c| *c == 0).filter(|tag| !tag.is_empty()) {
                        if let Some(locale) = Self::from_tag(&String::from_utf16_lossy(tag)) {
                            return locale;
                        }
                    }
                }
            }
        }
        Self::EnUs
    }

    #[cfg(not(windows))]
    pub fn system() -> Locale {
        Self::EnUs
    }

    fn catalog(self) -> &'static HashMap<String, String> {
        static CATALOGS: [OnceLock<HashMap<String, String>>; Locale::ALL.len()] =
            [const { OnceLock::new() }; Locale::ALL.len()];
        CATALOGS[self as usize].get_or_init(|| {
            let json = match self {
                Locale::ZhCn => include_str!("../../../locales/zh-CN/native.json"),
                Locale::ZhTw => include_str!("../../../locales/zh-TW/native.json"),
                Locale::EnUs => include_str!("../../../locales/en-US/native.json"),
                Locale::EsEs => include_str!("../../../locales/es-ES/native.json"),
                Locale::DeDe => include_str!("../../../locales/de-DE/native.json"),
                Locale::JaJp => include_str!("../../../locales/ja-JP/native.json"),
                Locale::KoKr => include_str!("../../../locales/ko-KR/native.json"),
                Locale::FrFr => include_str!("../../../locales/fr-FR/native.json"),
                Locale::RuRu => include_str!("../../../locales/ru-RU/native.json"),
                Locale::TrTr => include_str!("../../../locales/tr-TR/native.json"),
                Locale::PtBr => include_str!("../../../locales/pt-BR/native.json"),
                Locale::ItIt => include_str!("../../../locales/it-IT/native.json"),
                Locale::HeIl => include_str!("../../../locales/he-IL/native.json"),
                Locale::UkUa => include_str!("../../../locales/uk-UA/native.json"),
                Locale::ArSa => include_str!("../../../locales/ar-SA/native.json"),
            };
            let mut map = HashMap::new();
            // The catalogs are checked by scripts/i18n.mjs; a broken one only
            // leaves keys showing.
            if let Ok(value) = serde_json::from_str(json) {
                flatten("", value, &mut map);
            }
            map
        })
    }
}

/// Nested objects become dotted keys: `{"tray": {"quit": "…"}}` is `tray.quit`.
fn flatten(prefix: &str, value: serde_json::Value, out: &mut HashMap<String, String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                let key = if prefix.is_empty() {
                    key
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&key, value, out);
            }
        }
        serde_json::Value::String(text) => {
            out.insert(prefix.to_string(), text);
        }
        _ => {}
    }
}

const UNSET: u8 = u8::MAX;
static CURRENT: AtomicU8 = AtomicU8::new(UNSET);

type Entries = HashMap<String, String>;
type EmbeddedSections = &'static [(&'static str, &'static str)];

enum ApplicationCatalog {
    Loaded(Entries),
    Embedded {
        sections: EmbeddedSections,
        entries: OnceLock<Entries>,
    },
}

impl ApplicationCatalog {
    fn entries(&self) -> &Entries {
        match self {
            Self::Loaded(entries) => entries,
            Self::Embedded { sections, entries } => {
                entries.get_or_init(|| parse_sections(sections))
            }
        }
    }
}

fn parse_sections(sections: &[(&str, &str)]) -> Entries {
    let mut entries = HashMap::new();
    for (namespace, json) in sections {
        if let Ok(value) = serde_json::from_str(json) {
            flatten(namespace, value, &mut entries);
        }
    }
    entries
}

static APPLICATION_CATALOGS: [OnceLock<ApplicationCatalog>; Locale::ALL.len()] =
    [const { OnceLock::new() }; Locale::ALL.len()];

/// Registers additional application catalogs without coupling collectors or
/// service executables to a particular user interface.
pub fn register_catalog(locale: Locale, sections: &[(&str, &str)]) {
    APPLICATION_CATALOGS[locale as usize]
        .get_or_init(|| ApplicationCatalog::Loaded(parse_sections(sections)));
}

/// Registers static resources without parsing languages the application never looks up.
pub fn register_embedded_catalog(locale: Locale, sections: EmbeddedSections) {
    APPLICATION_CATALOGS[locale as usize].get_or_init(|| ApplicationCatalog::Embedded {
        sections,
        entries: OnceLock::new(),
    });
}

/// Set on a child process's command to have it use the parent's locale.
pub const ENV: &str = "ARGUS_LOCALE";

pub fn locale() -> Locale {
    match CURRENT.load(Ordering::Relaxed) {
        UNSET => {
            let initial = std::env::var(ENV)
                .ok()
                .and_then(|tag| Locale::from_tag(&tag))
                .unwrap_or_else(Locale::system);
            match CURRENT.compare_exchange(
                UNSET,
                initial as u8,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => initial,
                Err(n) => Locale::ALL[n as usize],
            }
        }
        n => Locale::ALL[n as usize],
    }
}

/// Shows `locale`'s own texts, without an overlay.
pub fn set_locale(locale: Locale) {
    set_language(locale, None);
}

/// Shows `overlay`'s texts, and `locale`'s for those it lacks.
pub fn set_language(locale: Locale, overlay: Option<Arc<Overlay>>) {
    CURRENT.store(locale as u8, Ordering::Relaxed);
    OVERLAID.store(overlay.is_some(), Ordering::Relaxed);
    OVERLAY.store(overlay);
    // Last: whoever finds the new revision finds the new texts.
    REVISION.fetch_add(1, Ordering::Release);
}

/// Texts shown in place of the built-in ones: a language plugin's, checked
/// by whoever makes the overlay. It holds the keys it has texts for and
/// nothing else, so what is not to be replaced is not in it.
pub struct Overlay {
    tag: &'static str,
    texts: HashMap<String, String>,
    plural: Box<dyn Fn(&str) -> &'static str + Send + Sync>,
}

impl Overlay {
    /// `tag` names the language of the texts, `plural` gives the plural form
    /// for a number as `21` or `1.5`.
    pub fn new(
        tag: &str,
        texts: HashMap<String, String>,
        plural: impl Fn(&str) -> &'static str + Send + Sync + 'static,
    ) -> Self {
        // Text painters keep the tag of the language they were made for: one
        // short string per language ever shown.
        static TAGS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
        let mut tags = TAGS.lock().unwrap_or_else(|broken| broken.into_inner());
        let known = tags.iter().find(|known| **known == tag).copied();
        let tag = known.unwrap_or_else(|| {
            let tag: &'static str = String::leak(tag.to_owned());
            tags.push(tag);
            tag
        });
        Self {
            tag,
            texts,
            plural: Box::new(plural),
        }
    }

    pub fn tag(&self) -> &'static str {
        self.tag
    }

    /// The characters beyond basic Latin these texts use most, up to
    /// `most`: what a font family has to have to show them.
    pub fn letters(&self, most: usize) -> String {
        let mut counts: HashMap<char, usize> = HashMap::new();
        for c in self.texts.values().flat_map(|text| text.chars()) {
            if !c.is_ascii() && c.is_alphabetic() {
                *counts.entry(c).or_default() += 1;
            }
        }
        let mut letters: Vec<_> = counts.into_iter().collect();
        letters.sort_unstable_by_key(|(c, count)| (std::cmp::Reverse(*count), *c));
        letters.into_iter().take(most).map(|(c, _)| c).collect()
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.texts
            .get(key)
            .or_else(|| self.texts.get(&format!("{key}.other")))
            .map(String::as_str)
    }

    fn template(&self, key: &str, count: Option<&str>) -> Option<&str> {
        count
            .and_then(|count| {
                [(self.plural)(count), "other"]
                    .into_iter()
                    .find_map(|form| self.texts.get(&format!("{key}.{form}")))
            })
            .or_else(|| self.texts.get(key))
            .map(String::as_str)
    }
}

static OVERLAY: ArcSwapOption<Overlay> = ArcSwapOption::const_empty();
/// Whether there is one: all that a lookup costs where there is none.
static OVERLAID: AtomicBool = AtomicBool::new(false);

fn overlaid<R>(read: impl FnOnce(&Overlay) -> Option<R>) -> Option<R> {
    if !OVERLAID.load(Ordering::Relaxed) {
        return None;
    }
    OVERLAY.load().as_deref().and_then(read)
}

/// The overlay in use.
pub fn overlay() -> Option<Arc<Overlay>> {
    OVERLAY.load_full()
}

/// The language of the text on screen, for what sets it: the overlay's, or
/// the locale's. What is chosen by language beyond that (pages of the
/// website, release notes) goes by [`locale`].
pub fn shown_tag() -> &'static str {
    overlaid(|overlay| Some(overlay.tag)).unwrap_or_else(|| locale().tag())
}

static REVISION: AtomicU32 = AtomicU32::new(1);

/// Which texts are shown: another value after every change of language or
/// overlay. Whatever is kept of a text (its width, its picture) is kept with
/// this. The default is never the present one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Revision(u32);

pub fn revision() -> Revision {
    Revision(REVISION.load(Ordering::Acquire))
}

/// The text for `key` in the current locale; use [`tr!`](crate::tr).
pub fn text(key: &str) -> String {
    overlaid(|overlay| overlay.text(key).map(str::to_owned))
        .unwrap_or_else(|| lookup(locale(), key).to_string())
}

/// The text for `key` in a given locale, for text that must not depend on the
/// current one (a file several people may read).
pub fn text_in(locale: Locale, key: &str) -> String {
    lookup(locale, key).to_string()
}

/// The text for `key` with each `{name}` replaced; use [`tr!`](crate::tr).
pub fn format(key: &str, args: &[(&str, &dyn Display)]) -> String {
    format_shown(key, args, raw_count(args).as_deref())
}

/// Formats without changing the process-wide language (also used by tests).
pub fn format_in(locale: Locale, key: &str, args: &[(&str, &dyn Display)]) -> String {
    format_args(locale, key, args, raw_count(args).as_deref())
}

fn raw_count(args: &[(&str, &dyn Display)]) -> Option<String> {
    args.iter()
        .find(|(name, _)| *name == "count")
        .map(|(_, value)| value.to_string())
}

/// Selects a plural from the raw number while `args` may display a regional count.
pub fn format_count(key: &str, count: impl Display, args: &[(&str, &dyn Display)]) -> String {
    format_shown(key, args, Some(&count.to_string()))
}

fn format_shown(key: &str, args: &[(&str, &dyn Display)], count: Option<&str>) -> String {
    overlaid(|overlay| Some(render(overlay.template(key, count)?, args)))
        .unwrap_or_else(|| format_args(locale(), key, args, count))
}

fn format_args(
    locale: Locale,
    key: &str,
    args: &[(&str, &dyn Display)],
    count: Option<&str>,
) -> String {
    for candidate in [locale, Locale::EnUs, Locale::SOURCE] {
        if let Some(count) = count {
            for form in [plural(candidate, count), "other"] {
                if let Some(template) = own_text(candidate, &format!("{key}.{form}")) {
                    return render(template, args);
                }
            }
        }
        if let Some(template) = own_text(candidate, key) {
            return render(template, args);
        }
    }
    key.to_owned()
}

/// CLDR cardinal categories for the supported languages. Counts are passed
/// as raw numbers, before display formatting. Visible fractions matter in Russian.
fn plural(locale: Locale, count: &str) -> &'static str {
    let Ok(n) = count.parse::<f64>() else {
        return "other";
    };
    if !n.is_finite() {
        return "other";
    }
    let n = n.abs();
    let integer = count
        .trim_start_matches(['-', '+'])
        .split('.')
        .next()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(n.trunc() as u64);
    let fraction = count
        .split_once('.')
        .is_some_and(|(_, digits)| !digits.is_empty());
    match locale {
        Locale::ZhCn | Locale::ZhTw | Locale::JaJp | Locale::KoKr => "other",
        Locale::RuRu | Locale::UkUa if !fraction && n.fract() == 0. => {
            match (integer % 10, integer % 100) {
                (1, last) if last != 11 => "one",
                (2..=4, last) if !(12..=14).contains(&last) => "few",
                _ => "many",
            }
        }
        Locale::HeIl if !fraction && n.fract() == 0. && integer == 1 => "one",
        Locale::HeIl if !fraction && n.fract() == 0. && integer == 2 => "two",
        Locale::HeIl if integer == 0 && fraction => "one",
        Locale::ArSa if n.fract() == 0. => match integer {
            0 => "zero",
            1 => "one",
            2 => "two",
            _ if (3..=10).contains(&(integer % 100)) => "few",
            _ if (11..=99).contains(&(integer % 100)) => "many",
            _ => "other",
        },
        Locale::FrFr | Locale::PtBr if integer <= 1 => "one",
        Locale::FrFr | Locale::EsEs | Locale::PtBr | Locale::ItIt
            if n != 0. && !fraction && n.fract() == 0. && integer.is_multiple_of(1_000_000) =>
        {
            "many"
        }
        Locale::EsEs | Locale::TrTr if n == 1. => "one",
        Locale::EnUs | Locale::DeDe | Locale::ItIt if n == 1. && !fraction => "one",
        _ => "other",
    }
}

fn render(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 1..];
        let value = tail
            .find('}')
            .and_then(|end| Some((args.iter().find(|(n, _)| *n == &tail[..end])?, end)));
        match value {
            Some(((_, value), end)) => {
                out.push_str(&value.to_string());
                rest = &tail[end + 1..];
            }
            None => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The text `locale`'s own catalogs have for `key`, without another language
/// or a plugin standing in for it. A message with plural forms has one text
/// per form (`key.other`).
pub fn own_text(locale: Locale, key: &str) -> Option<&'static str> {
    locale
        .catalog()
        .get(key)
        .or_else(|| {
            APPLICATION_CATALOGS[locale as usize]
                .get()
                .and_then(|catalog| catalog.entries().get(key))
        })
        .map(String::as_str)
}

/// Every text in `locale`'s catalogs with its key: the core's and those the
/// application registered, a message with plural forms as one entry per form
/// (`key.one`, `key.other`). Templates keep their `{placeholders}`. For tests
/// that tell the interface's own text from data.
pub fn texts(locale: Locale) -> impl Iterator<Item = (&'static str, &'static str)> {
    let application = APPLICATION_CATALOGS[locale as usize]
        .get()
        .into_iter()
        .flat_map(|catalog| catalog.entries().iter());
    locale
        .catalog()
        .iter()
        .chain(application)
        .map(|(key, text)| (key.as_str(), text.as_str()))
}

fn lookup(locale: Locale, key: &str) -> &str {
    [locale, Locale::EnUs, Locale::SOURCE]
        .into_iter()
        .find_map(|candidate| {
            own_text(candidate, key).or_else(|| own_text(candidate, &format!("{key}.other")))
        })
        .unwrap_or(key)
}

/// Looks up user-facing text: `tr!("tray.quit")`, or with placeholders,
/// `tr!("tray.update", version = v)` for `"更新到 {version}…"`.
/// scripts/i18n.mjs checks that every key used this way exists.
#[macro_export]
macro_rules! tr {
    ($key:literal) => {
        $crate::i18n::text($key)
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::format(
            $key,
            &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+],
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_parse_and_share_keys() {
        fn keys(catalog: &HashMap<String, String>) -> std::collections::BTreeSet<&str> {
            catalog
                .keys()
                .map(|key| {
                    key.rsplit_once('.')
                        .filter(|(_, form)| {
                            matches!(*form, "zero" | "one" | "two" | "few" | "many" | "other")
                        })
                        .map_or(key.as_str(), |(root, _)| root)
                })
                .collect()
        }
        let source = Locale::SOURCE.catalog();
        assert!(!source.is_empty());
        for locale in Locale::ALL {
            let catalog = locale.catalog();
            assert_eq!(keys(catalog), keys(source), "{}", locale.tag());
        }
    }

    #[test]
    fn regions_and_scripts_resolve_without_changing_global_language() {
        for (tag, locale) in [
            ("ES-mx", Locale::EsEs),
            ("de_AT", Locale::DeDe),
            ("fr-CA", Locale::FrFr),
            ("ja", Locale::JaJp),
            ("ko", Locale::KoKr),
            ("KO_kr", Locale::KoKr),
            ("ru-KZ", Locale::RuRu),
            ("tr", Locale::TrTr),
            ("tr-CY", Locale::TrTr),
            ("pt", Locale::PtBr),
            ("pt-PT", Locale::PtBr),
            ("he", Locale::HeIl),
            ("uk-UA", Locale::UkUa),
            ("uk", Locale::UkUa),
            ("ar", Locale::ArSa),
            ("AR_eg", Locale::ArSa),
            ("it", Locale::ItIt),
            ("it-CH", Locale::ItIt),
            ("zh-Hant-TW", Locale::ZhTw),
            ("zh_HK", Locale::ZhTw),
            ("zh-MO", Locale::ZhTw),
            ("zh-TW", Locale::ZhTw),
            ("zh-Hant-CN", Locale::ZhTw),
            ("zh-Hans-TW", Locale::ZhCn),
            ("zh-CHT", Locale::ZhTw),
            ("zh-CHS", Locale::ZhCn),
            ("zh-SG", Locale::ZhCn),
            ("zh", Locale::ZhCn),
            ("zh-CN-x-hant", Locale::ZhCn),
            ("en-GB", Locale::EnUs),
        ] {
            assert_eq!(Locale::from_tag(tag), Some(locale));
        }
        for tag in ["", "system", "des", "nl-NL"] {
            assert_eq!(Locale::from_tag(tag), None);
        }
        for (id, locale) in [
            (0x0c0a, Locale::EsEs),
            (0x080a, Locale::EsEs),
            (0x0807, Locale::DeDe),
            (0x0c0c, Locale::FrFr),
            (0x0411, Locale::JaJp),
            (0x0412, Locale::KoKr),
            (0x0419, Locale::RuRu),
            (0x041f, Locale::TrTr),
            (0x0416, Locale::PtBr),
            (0x0816, Locale::PtBr),
            (0x040d, Locale::HeIl),
            (0x0422, Locale::UkUa),
            (0x0401, Locale::ArSa),
            (0x0c01, Locale::ArSa),
            (0x0410, Locale::ItIt),
            (0x0810, Locale::ItIt),
            (0x0404, Locale::ZhTw),
            (0x0c04, Locale::ZhTw),
            (0x1404, Locale::ZhTw),
            (0x7c04, Locale::ZhTw),
            (0x0804, Locale::ZhCn),
            (0x1004, Locale::ZhCn),
            (0x0004, Locale::ZhCn),
        ] {
            assert_eq!(Locale::from_langid(id), Some(locale));
        }
        for locale in Locale::ALL {
            assert_eq!(Locale::from_tag(locale.tag()), Some(locale));
        }
    }

    #[test]
    fn cardinal_rules_cover_zero_teens_decimals_and_millions() {
        for (count, form) in [
            ("0", "other"),
            ("1", "one"),
            ("1.0", "other"),
            ("0.5", "other"),
            ("1.5", "other"),
            ("2", "other"),
            ("11", "other"),
            ("1000000", "many"),
            ("1000001", "other"),
        ] {
            assert_eq!(plural(Locale::ItIt, count), form, "{count}");
        }
        for (count, form) in [
            ("0", "many"),
            ("1", "one"),
            ("2", "few"),
            ("5", "many"),
            ("11", "many"),
            ("14", "many"),
            ("21", "one"),
            ("22", "few"),
            ("25", "many"),
            ("101", "one"),
            ("1.0", "other"),
            ("1.5", "other"),
            ("-22", "few"),
        ] {
            assert_eq!(plural(Locale::RuRu, count), form, "{count}");
            assert_eq!(plural(Locale::UkUa, count), form, "{count}");
        }
        for locale in [Locale::ZhCn, Locale::ZhTw, Locale::JaJp, Locale::KoKr] {
            for count in ["0", "1", "2", "1.5"] {
                assert_eq!(plural(locale, count), "other");
            }
        }
        for locale in [Locale::FrFr, Locale::PtBr] {
            for count in ["0", "0.5", "1", "1.5"] {
                assert_eq!(plural(locale, count), "one", "{locale:?}: {count}");
            }
            assert_eq!(plural(locale, "2"), "other");
        }
        for locale in [Locale::FrFr, Locale::EsEs, Locale::PtBr] {
            assert_eq!(plural(locale, "1000000"), "many");
            assert_eq!(plural(locale, "1000000.0"), "other");
        }
        assert_eq!(plural(Locale::RuRu, "9007199254741021"), "one");
        assert_eq!(plural(Locale::EsEs, "1.0"), "one");
        for (count, form) in [
            ("0", "zero"),
            ("1", "one"),
            ("1.0", "one"),
            ("2", "two"),
            ("3", "few"),
            ("10", "few"),
            ("11", "many"),
            ("99", "many"),
            ("100", "other"),
            ("102", "other"),
            ("103", "few"),
            ("111", "many"),
            ("1.5", "other"),
            ("-3", "few"),
        ] {
            assert_eq!(plural(Locale::ArSa, count), form, "{count}");
        }
        for (count, form) in [
            ("0", "other"),
            ("1", "one"),
            ("1.0", "one"),
            ("2", "other"),
            ("1.5", "other"),
        ] {
            assert_eq!(plural(Locale::TrTr, count), form, "{count}");
        }
        for locale in [Locale::EnUs, Locale::DeDe] {
            assert_eq!(plural(locale, "1.0"), "other");
        }
        for (count, form) in [
            ("0", "other"),
            ("1", "one"),
            ("2", "two"),
            ("3", "other"),
            ("12", "other"),
            ("0.5", "one"),
            ("1.0", "other"),
            ("2.5", "other"),
        ] {
            assert_eq!(plural(Locale::HeIl, count), form, "{count}");
        }
    }

    #[test]
    fn an_overlay_answers_for_the_texts_it_has() {
        // Asked directly: the language in use is the whole process's.
        let overlay = Overlay::new(
            "nl-NL",
            [
                ("page", "Pagina"),
                ("rows.one", "{count} rij"),
                ("rows.other", "{count} rijen"),
                ("lines", "{count} regels"),
            ]
            .map(|(key, text)| (key.to_owned(), text.to_owned()))
            .into(),
            |count| if count == "1" { "one" } else { "other" },
        );
        assert_eq!(overlay.text("page"), Some("Pagina"));
        assert_eq!(overlay.text("rows"), Some("{count} rijen"));
        assert_eq!(overlay.text("tray.quit"), None);
        assert_eq!(overlay.template("rows", Some("1")), Some("{count} rij"));
        assert_eq!(overlay.template("rows", Some("2")), Some("{count} rijen"));
        assert_eq!(overlay.template("lines", Some("1")), Some("{count} regels"));
        assert_eq!(overlay.template("page", None), Some("Pagina"));
        assert_eq!(overlay.template("tray.update", None), None);
        assert_eq!(overlay.letters(8), "");
        let letters = [("a", "xéàé"), ("b", "é à ß 1–2")];
        let again = Overlay::new(
            "nl-NL",
            letters.map(|(k, v)| (k.to_owned(), v.to_owned())).into(),
            |_| "other",
        );
        assert_eq!(again.letters(2), "éà");
        assert!(std::ptr::eq(overlay.tag(), again.tag()));
        assert_ne!(revision(), Revision::default());
    }

    #[test]
    fn renders_placeholders() {
        let args: [(&str, &dyn Display); 2] = [("a", &1), ("b", &"x")];
        assert_eq!(render("{a} and {b}, {a}", &args), "1 and x, 1");
        assert_eq!(render("{c} {a", &args), "{c} {a");
        assert_eq!(lookup(Locale::EnUs, "no.such.key"), "no.such.key");
    }

    #[test]
    fn grouped_counts_keep_the_raw_plural_category() {
        let args: [(&str, &dyn Display); 1] = [("count", &"1.021")];
        let template = own_text(Locale::RuRu, "installer.moreProcesses.one").unwrap();
        assert_eq!(
            format_args(Locale::RuRu, "installer.moreProcesses", &args, Some("1021")),
            render(template, &args)
        );
    }
}
