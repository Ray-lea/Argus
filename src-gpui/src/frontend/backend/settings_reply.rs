//! A settings answer as it lands on the interface thread.

use crate::settings::{Settings, SettingsView};

/// The settings `view` with the theme and language as they are `now`. Only
/// the interface thread changes those two (`set_theme`, `set_language`: at
/// once, in memory), so they are never newer in an answer than in the
/// settings themselves; an answer read off that thread before such a change
/// but landing after it would otherwise show the earlier choice on the
/// settings page until the next answer.
pub(super) fn with_appearance_of(mut view: SettingsView, now: &Settings) -> SettingsView {
    view.settings.theme = now.theme;
    view.settings.language = now.language;
    view.settings
        .language_plugin
        .clone_from(&now.language_plugin);
    view
}

#[cfg(test)]
mod tests {
    use super::with_appearance_of;
    use crate::settings::{Language, Settings, SettingsView, Theme};
    use argus_core::i18n::Locale;

    /// An answer read before the theme and language changed lands after
    /// them: it keeps its own settings, and the theme and language chosen
    /// since.
    #[test]
    fn an_older_answer_keeps_the_theme_and_language_chosen_since() {
        let mut read = SettingsView::default();
        read.settings.theme = Theme::Light;
        read.settings.language = Language::Locale(Locale::ZhCn);
        read.settings.close_to_tray = true;
        read.autostart = true;
        let now = Settings {
            theme: Theme::Dark,
            language: Language::Locale(Locale::EnUs),
            close_to_tray: false,
            ..Settings::default()
        };
        let shown = with_appearance_of(read, &now);
        assert_eq!(shown.settings.theme, Theme::Dark);
        assert_eq!(shown.settings.language, Language::Locale(Locale::EnUs));
        // What the answer itself told stands.
        assert!(shown.settings.close_to_tray);
        assert!(shown.autostart);
    }
}
