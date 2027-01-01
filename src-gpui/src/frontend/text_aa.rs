//! Session-only comparison of Windows text masks. The baseline delegates to
//! the system so applications never force LCD coverage over a user's choice.
use super::{Desktop, label};
use gpui_kit::{AnyElement, App, Context, TextRenderingMode, component::ActiveTheme, font};
use std::sync::OnceLock;

const MODES: [(&str, &str, TextRenderingMode); 4] = [
    (
        "system",
        "settings.appearance.aaSystem",
        TextRenderingMode::PlatformDefault,
    ),
    (
        "clear",
        "settings.appearance.aaClear",
        TextRenderingMode::Grayscale,
    ),
    (
        "soft",
        "settings.appearance.aaSoft",
        TextRenderingMode::GrayscaleSoft,
    ),
    (
        "hybrid",
        "settings.appearance.aaHybrid",
        TextRenderingMode::GrayscaleHybrid,
    ),
];

fn parse(value: &str) -> Option<TextRenderingMode> {
    MODES.iter().find(|m| m.0 == value).map(|m| m.2)
}

fn requested() -> Option<TextRenderingMode> {
    static PROFILE: OnceLock<Option<TextRenderingMode>> = OnceLock::new();
    *PROFILE.get_or_init(|| parse(&std::env::var("ARGUS_GPUI_TEXT_AA").ok()?))
}

pub(super) fn visible(test: bool) -> bool {
    (cfg!(debug_assertions) && !test) || requested().is_some()
}

pub(super) fn initialize(cx: &mut App) {
    if let Some(mode) = requested() {
        cx.set_text_rendering_mode(mode);
    }
}

impl Desktop {
    pub(super) fn text_aa_select(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = cx.text_rendering_mode();
        let system = cx.text_system();
        let face = system.resolve_font(&font(cx.theme().font_family.clone()));
        let recommended = system.recommended_rendering_mode(face, cx.theme().font_size);
        let mut options = MODES.map(|(_, key, _)| label(key));
        if recommended == TextRenderingMode::Grayscale {
            options[0] = label("settings.appearance.aaSystemGray");
        }
        self.select(
            "settings-text-aa",
            label("settings.appearance.aaTitle"),
            options.into(),
            MODES.iter().position(|m| m.2 == current),
            false,
            |_, index, window, cx| {
                let mode = MODES[index].2;
                if cx.text_rendering_mode() != mode {
                    cx.set_text_rendering_mode(mode);
                    // Repaint cached views and any other open GPUI windows.
                    window.refresh();
                    cx.refresh_windows();
                    cx.notify();
                }
            },
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{MODES, parse};

    #[test]
    fn only_named_profiles_enable_the_experiment() {
        for (key, _, mode) in MODES {
            assert_eq!(parse(key), Some(mode));
        }
        assert_eq!(parse(""), None);
        assert_eq!(parse("unknown"), None);
    }
}
