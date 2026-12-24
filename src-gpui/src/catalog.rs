//! The desktop registers its existing catalogs with the shared translation API
//! (`argus_view_logic::catalog`, which embeds them).
use argus_core::i18n::{self, Locale, Overlay};
use argus_plugin::{LanguageTag, Script};
use std::sync::Arc;

pub use argus_view_logic::catalog::register;

/// Sets the language of all text to a built-in one.
pub fn set_locale(locale: Locale) {
    set_language(locale, None);
}

/// Sets the language of all text: a language plugin's, or without one
/// `locale`'s, which also stands in for what the plugin leaves out. The
/// component library keeps a catalog of its own for what it draws itself
/// (accessibility labels, the touch edit menu): it follows `locale`, and
/// falls back to English for the languages it lacks.
pub fn set_language(locale: Locale, overlay: Option<Arc<Overlay>>) {
    i18n::set_language(locale, overlay);
    gpui_kit::component::set_locale(locale.tag());
    gpui_kit::gpui::set_right_to_left_interface(script().right_to_left());
}

/// The script of the text on screen.
fn script() -> Script {
    LanguageTag::parse(i18n::shown_tag()).map_or(Script::Other, |tag| tag.script())
}

/// The theme's font lists for the script of the text on screen, for the
/// characters the interface's family lacks.
pub(crate) fn script_fonts() -> &'static [&'static str] {
    match script() {
        Script::Japanese => &["japanese"],
        Script::Korean => &["korean"],
        Script::TraditionalChinese => &["traditionalChinese"],
        // Segoe UI Variable has no Hebrew; Segoe UI does.
        Script::Hebrew => &["hebrew"],
        Script::Arabic => &["arabic"],
        // The rest are plugins' alone.
        Script::Thai | Script::Lao | Script::Khmer => &["southeastAsian", "fallback"],
        Script::Devanagari
        | Script::Bengali
        | Script::Gurmukhi
        | Script::Gujarati
        | Script::Oriya
        | Script::Tamil
        | Script::Telugu
        | Script::Kannada
        | Script::Malayalam
        | Script::Sinhala => &["indic", "fallback"],
        Script::Myanmar => &["myanmar", "fallback"],
        Script::Tibetan => &["tibetan", "fallback"],
        Script::Ethiopic | Script::Nko => &["african", "fallback"],
        Script::Thaana => &["thaana", "fallback"],
        Script::Syriac => &["syriac", "fallback"],
        Script::Latin
        | Script::Cyrillic
        | Script::Greek
        | Script::Armenian
        | Script::Georgian
        | Script::SimplifiedChinese
        | Script::Other => &["fallback"],
    }
}

#[cfg(test)]
mod tests {
    use argus_core::i18n::Locale;
    use argus_plugin::LanguageTag;

    #[test]
    fn every_built_in_language_is_a_tag_plugins_could_have() {
        for locale in Locale::ALL {
            let tag = LanguageTag::parse(locale.tag()).unwrap();
            assert_eq!(tag.as_str(), locale.tag());
            assert_eq!(
                tag.script().right_to_left(),
                matches!(locale, Locale::HeIl | Locale::ArSa | Locale::FaIr)
            );
        }
    }
}
