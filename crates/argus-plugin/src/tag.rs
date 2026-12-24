//! A plugin's language. It names a tag only; how the language is written is
//! the host's to decide from these tables.

/// `language[-Script][-REGION]` in its canonical spelling, as `nl-NL` or
/// `sr-Latn-RS`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LanguageTag {
    tag: String,
    script: Script,
}

/// The writing system of a language, for its direction and its fonts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Script {
    Latin,
    Cyrillic,
    Greek,
    Armenian,
    Georgian,
    Hebrew,
    Arabic,
    Syriac,
    Thaana,
    Nko,
    Devanagari,
    Bengali,
    Gurmukhi,
    Gujarati,
    Oriya,
    Tamil,
    Telugu,
    Kannada,
    Malayalam,
    Sinhala,
    Thai,
    Lao,
    Tibetan,
    Myanmar,
    Khmer,
    Ethiopic,
    SimplifiedChinese,
    TraditionalChinese,
    Japanese,
    Korean,
    /// One this table does not know: the system chooses the fonts.
    Other,
}

impl LanguageTag {
    pub fn parse(tag: &str) -> Option<Self> {
        let mut parts = tag.split('-');
        let language = parts.next()?;
        if !(2..=3).contains(&language.len()) || !language.bytes().all(|b| b.is_ascii_lowercase()) {
            return None;
        }
        // "Undetermined", "none", "several": not languages.
        if matches!(language, "und" | "zxx" | "mul" | "mis") {
            return None;
        }
        let mut next = parts.next();
        let script = next.filter(|part| {
            part.len() == 4
                && part.as_bytes()[0].is_ascii_uppercase()
                && part.bytes().skip(1).all(|b| b.is_ascii_lowercase())
        });
        if script.is_some() {
            next = parts.next();
        }
        let region = next.filter(|part| {
            part.len() == 2 && part.bytes().all(|b| b.is_ascii_uppercase())
                || part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit())
        });
        if next.is_some() != region.is_some() || parts.next().is_some() {
            return None;
        }
        Some(Self {
            tag: tag.to_owned(),
            script: script.map_or_else(|| script_of(language, region), named),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.tag
    }

    pub fn language(&self) -> &str {
        self.tag.split('-').next().unwrap_or_default()
    }

    pub fn script(&self) -> Script {
        self.script
    }
}

fn named(code: &str) -> Script {
    match code {
        "Latn" => Script::Latin,
        "Cyrl" => Script::Cyrillic,
        "Grek" => Script::Greek,
        "Armn" => Script::Armenian,
        "Geor" => Script::Georgian,
        "Hebr" => Script::Hebrew,
        "Arab" => Script::Arabic,
        "Syrc" => Script::Syriac,
        "Thaa" => Script::Thaana,
        "Nkoo" => Script::Nko,
        "Deva" => Script::Devanagari,
        "Beng" => Script::Bengali,
        "Guru" => Script::Gurmukhi,
        "Gujr" => Script::Gujarati,
        "Orya" => Script::Oriya,
        "Taml" => Script::Tamil,
        "Telu" => Script::Telugu,
        "Knda" => Script::Kannada,
        "Mlym" => Script::Malayalam,
        "Sinh" => Script::Sinhala,
        "Thai" => Script::Thai,
        "Laoo" => Script::Lao,
        "Tibt" => Script::Tibetan,
        "Mymr" => Script::Myanmar,
        "Khmr" => Script::Khmer,
        "Ethi" => Script::Ethiopic,
        "Hans" => Script::SimplifiedChinese,
        "Hant" => Script::TraditionalChinese,
        "Jpan" => Script::Japanese,
        "Kore" => Script::Korean,
        _ => Script::Other,
    }
}

/// The script a language is usually written in (CLDR's likely subtags).
fn script_of(language: &str, region: Option<&str>) -> Script {
    match language {
        "be" | "bg" | "mk" | "ru" | "uk" | "sr" | "kk" | "ky" | "tg" | "tt" | "mn" | "ba"
        | "cv" | "sah" | "ce" | "os" | "ab" | "rue" => Script::Cyrillic,
        "el" => Script::Greek,
        "hy" => Script::Armenian,
        "ka" => Script::Georgian,
        "he" | "yi" => Script::Hebrew,
        "pa" if region == Some("PK") => Script::Arabic,
        "ar" | "fa" | "ur" | "ps" | "ckb" | "ug" | "sd" | "ks" | "lrc" | "mzn" | "prs" | "arz"
        | "ary" => Script::Arabic,
        "syr" => Script::Syriac,
        "dv" => Script::Thaana,
        "nqo" => Script::Nko,
        "hi" | "mr" | "ne" | "sa" | "kok" | "mai" | "bho" | "brx" | "doi" => Script::Devanagari,
        "bn" | "as" => Script::Bengali,
        "pa" => Script::Gurmukhi,
        "gu" => Script::Gujarati,
        "or" => Script::Oriya,
        "ta" => Script::Tamil,
        "te" => Script::Telugu,
        "kn" => Script::Kannada,
        "ml" => Script::Malayalam,
        "si" => Script::Sinhala,
        "th" => Script::Thai,
        "lo" => Script::Lao,
        "bo" | "dz" => Script::Tibetan,
        "my" => Script::Myanmar,
        "km" => Script::Khmer,
        "am" | "ti" => Script::Ethiopic,
        "zh" if matches!(region, Some("TW" | "HK" | "MO")) => Script::TraditionalChinese,
        "zh" => Script::SimplifiedChinese,
        "yue" => Script::TraditionalChinese,
        "ja" => Script::Japanese,
        "ko" => Script::Korean,
        _ => Script::Latin,
    }
}

impl Script {
    pub fn right_to_left(self) -> bool {
        matches!(
            self,
            Self::Hebrew | Self::Arabic | Self::Syriac | Self::Thaana | Self::Nko
        )
    }

    /// Whether words take zero width joiners and non-joiners.
    pub(crate) fn joins(self) -> bool {
        matches!(
            self,
            Self::Arabic
                | Self::Syriac
                | Self::Devanagari
                | Self::Bengali
                | Self::Gurmukhi
                | Self::Gujarati
                | Self::Oriya
                | Self::Tamil
                | Self::Telugu
                | Self::Kannada
                | Self::Malayalam
                | Self::Sinhala
                | Self::Myanmar
                | Self::Khmer
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_canonical() {
        for (tag, script) in [
            ("nl-NL", Script::Latin),
            ("nl", Script::Latin),
            ("sr-Latn-RS", Script::Latin),
            ("sr-RS", Script::Cyrillic),
            ("fa-IR", Script::Arabic),
            ("pa-IN", Script::Gurmukhi),
            ("pa-PK", Script::Arabic),
            ("zh-Hant", Script::TraditionalChinese),
            ("zh-HK", Script::TraditionalChinese),
            ("es-419", Script::Latin),
            ("fil-PH", Script::Latin),
        ] {
            let parsed = LanguageTag::parse(tag).unwrap();
            assert_eq!((parsed.as_str(), parsed.script()), (tag, script));
        }
        for tag in [
            "",
            "n",
            "NL-nl",
            "nl-nl",
            "nl_NL",
            "nl-",
            "-NL",
            "nl-NL-x-a",
            "nl-Latn-NL-1996",
            "und",
            "nl-NLD",
            "nl-NL\\..",
            "../nl",
            "nl NL",
            "нл",
        ] {
            assert_eq!(LanguageTag::parse(tag), None, "{tag}");
        }
        assert!(
            LanguageTag::parse("fa-IR")
                .unwrap()
                .script()
                .right_to_left()
        );
        assert!(
            !LanguageTag::parse("hi-IN")
                .unwrap()
                .script()
                .right_to_left()
        );
        assert_eq!(LanguageTag::parse("sr-Latn-RS").unwrap().language(), "sr");
    }
}
