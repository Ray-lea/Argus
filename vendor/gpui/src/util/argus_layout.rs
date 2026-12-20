//! Argus: device-pixel layout rounding helpers shared with custom table
//! elements so their boxes and text match GPUI's Taffy layout snapping.

use crate::{Bounds, Edges, Pixels, Size, point, px};

/// Rounds to the nearest integer with 0.5 ties toward zero, matching Taffy's
/// post-layout edge snapping.
#[inline]
pub fn round_half_toward_zero(value: f32) -> f32 {
    super::round_half_toward_zero(value)
}

/// Converts a logical pixel length to device pixels rounded half toward zero.
#[inline]
pub fn round_to_device_pixel(logical: f32, scale_factor: f32) -> f32 {
    super::round_to_device_pixel(logical, scale_factor)
}

/// Converts a logical stroke/border width to device pixels, snapping non-zero
/// widths to at least one device pixel.
#[inline]
pub fn round_stroke_to_device_pixel(logical: f32, scale_factor: f32) -> f32 {
    super::round_stroke_to_device_pixel(logical, scale_factor)
}

/// Converts a logical pixel length to device pixels, rounding down.
#[inline]
pub fn floor_to_device_pixel(logical: f32, scale_factor: f32) -> f32 {
    super::floor_to_device_pixel(logical, scale_factor)
}

/// Converts a logical pixel length to device pixels, rounding up.
#[inline]
pub fn ceil_to_device_pixel(logical: f32, scale_factor: f32) -> f32 {
    super::ceil_to_device_pixel(logical, scale_factor)
}

/// Insets `bounds` by `widths`, snapping each non-zero edge width to at least
/// one device pixel as Taffy's border-width rounding does.
#[inline]
pub fn snap_box_insets(
    bounds: Bounds<Pixels>,
    widths: Edges<Pixels>,
    scale_factor: f32,
) -> Bounds<Pixels> {
    let inset = |width: Pixels| {
        if width == px(0.) {
            px(0.)
        } else {
            px(round_stroke_to_device_pixel(f32::from(width), scale_factor) / scale_factor)
        }
    };
    Bounds::from_corners(
        bounds.origin + point(inset(widths.left), inset(widths.top)),
        bounds.bottom_right() - point(inset(widths.right), inset(widths.bottom)),
    )
}

/// Snaps a measured leaf text size to device pixels, matching GPUI's text
/// measurement (`ceil` on width in logical pixels) and Taffy's leaf rounding
/// (`ceil_to_device_pixel` on both axes).
#[inline]
pub fn snap_leaf_text_size(size: Size<Pixels>, scale_factor: f32) -> Size<f32> {
    crate::size(
        ceil_to_device_pixel(f32::from(size.width).max(0.0).ceil(), scale_factor),
        ceil_to_device_pixel(f32::from(size.height).max(0.0), scale_factor),
    )
}
