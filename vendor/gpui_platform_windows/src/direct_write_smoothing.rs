//! Windows retains a smoothing type even when smoothing itself is disabled.
//! Query the independent switches together, never on the glyph hot path.
use super::DirectWriteTextSystem;
use std::sync::atomic::Ordering;
use windows::Win32::{
    Graphics::DirectWrite::{DWRITE_PIXEL_GEOMETRY_FLAT, IDWriteFactory5},
    UI::WindowsAndMessaging::{
        FE_FONTSMOOTHINGCLEARTYPE, SPI_GETCLEARTYPE, SPI_GETFONTSMOOTHING,
        SPI_GETFONTSMOOTHINGTYPE, SYSTEM_PARAMETERS_INFO_ACTION, SystemParametersInfoW,
    },
};

fn parameter(action: SYSTEM_PARAMETERS_INFO_ACTION) -> Option<u32> {
    // These queries write one 32-bit BOOL or UINT.
    let mut value = 0u32;
    unsafe { SystemParametersInfoW(action, 0, Some((&raw mut value).cast()), Default::default()) }
        .ok()
        .map(|()| value)
}

fn enabled(
    get: impl Fn(SYSTEM_PARAMETERS_INFO_ACTION) -> Option<u32>,
    direct_write: impl FnOnce() -> bool,
) -> bool {
    get(SPI_GETFONTSMOOTHING).is_some_and(|v| v != 0)
        && get(SPI_GETCLEARTYPE).is_some_and(|v| v != 0)
        && get(SPI_GETFONTSMOOTHINGTYPE) == Some(FE_FONTSMOOTHINGCLEARTYPE)
        && direct_write()
}

pub(super) fn read(factory: &IDWriteFactory5) -> bool {
    enabled(parameter, || unsafe {
        factory.CreateRenderingParams().is_ok_and(|params| {
            params.GetClearTypeLevel() > 0.0
                && params.GetPixelGeometry() != DWRITE_PIXEL_GEOMETRY_FLAT
        })
    })
}

impl DirectWriteTextSystem {
    pub(crate) fn refresh_font_smoothing(&self) -> bool {
        self.apply_font_smoothing(read(&self.components.factory))
    }

    fn apply_font_smoothing(&self, enabled: bool) -> bool {
        self.components
            .system_subpixel_rendering
            .swap(enabled, Ordering::Relaxed)
            != enabled
    }

    #[cfg(test)]
    pub(crate) fn simulate_font_smoothing(&self, enabled: bool) {
        self.apply_font_smoothing(enabled);
    }
}

#[cfg(test)]
mod tests {
    use super::{DirectWriteTextSystem, enabled};
    use gpui::{FontId, PlatformTextSystem, TextRenderingMode, px};
    use windows::Win32::UI::WindowsAndMessaging::{
        FE_FONTSMOOTHINGCLEARTYPE, FE_FONTSMOOTHINGSTANDARD, SPI_GETCLEARTYPE,
        SPI_GETFONTSMOOTHING, SPI_GETFONTSMOOTHINGTYPE,
    };

    #[test]
    fn a_saved_lcd_type_does_not_override_disabled_smoothing_or_failed_queries() {
        let lcd = Some(FE_FONTSMOOTHINGCLEARTYPE);
        for (smooth, clear, kind, geometry, expected) in [
            (Some(1), Some(1), lcd, true, true),
            (Some(0), Some(1), lcd, true, false),
            (Some(1), Some(0), lcd, true, false),
            (
                Some(1),
                Some(1),
                Some(FE_FONTSMOOTHINGSTANDARD),
                true,
                false,
            ),
            (Some(1), Some(1), lcd, false, false),
            (None, Some(1), lcd, true, false),
            (Some(1), None, lcd, true, false),
            (Some(1), Some(1), None, true, false),
        ] {
            let result = enabled(
                |action| match action {
                    SPI_GETFONTSMOOTHING => smooth,
                    SPI_GETCLEARTYPE => clear,
                    SPI_GETFONTSMOOTHINGTYPE => kind,
                    _ => unreachable!(),
                },
                || geometry,
            );
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn recommendation_changes_in_place_only_on_transitions() -> anyhow::Result<()> {
        let system = DirectWriteTextSystem::new()?;
        let mode = || system.recommended_rendering_mode(FontId(0), px(13.));
        system.apply_font_smoothing(true);
        assert_eq!(mode(), TextRenderingMode::Subpixel);
        assert!(system.apply_font_smoothing(false));
        assert_eq!(mode(), TextRenderingMode::Grayscale);
        assert!(!system.apply_font_smoothing(false));
        assert!(system.apply_font_smoothing(true));
        assert_eq!(mode(), TextRenderingMode::Subpixel);
        Ok(())
    }
}
