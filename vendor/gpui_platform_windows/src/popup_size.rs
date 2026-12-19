//! Size the first render target of an initially hidden popup.
use super::{CW_USEDEFAULT, Pixels, Size, WindowKind};

/// Hidden windows defer their client placement until shown. During creation
/// Windows can give even a small popup most of the desktop as its temporary
/// size. Use the requested size as an outer estimate for this first surface.
/// Normal placement still measures the actual non-client margins and DPI.
pub(super) fn creation_size(
    kind: &WindowKind,
    shown: bool,
    size: Size<Pixels>,
    scale: f32,
) -> (i32, i32) {
    if !shown && *kind == WindowKind::PopUp {
        let pixels = size.to_device_pixels(scale);
        if pixels.width.0 > 0 && pixels.height.0 > 0 {
            return (pixels.width.0, pixels.height.0);
        }
    }
    (CW_USEDEFAULT, CW_USEDEFAULT)
}

#[cfg(test)]
mod tests {
    use super::{CW_USEDEFAULT, WindowKind, creation_size};
    use gpui::{px, size};

    #[test]
    fn only_hidden_popups_with_dimensions_use_the_early_size() {
        let panel = size(px(280.), px(120.));
        let default = (CW_USEDEFAULT, CW_USEDEFAULT);
        let popup = &WindowKind::PopUp;
        assert_eq!(creation_size(popup, false, panel, 1.5), (420, 180));
        assert_eq!(creation_size(popup, false, panel, 2.), (560, 240));
        assert_eq!(creation_size(popup, true, panel, 1.5), default);
        assert_eq!(
            creation_size(popup, false, size(px(0.), px(4.)), 1.),
            default
        );
        assert_eq!(
            creation_size(&WindowKind::Normal, false, panel, 1.5),
            default
        );
    }
}
