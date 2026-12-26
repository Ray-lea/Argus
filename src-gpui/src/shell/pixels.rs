//! Colours and coverage that the taskbar monitor and the live tray icon draw
//! with, on premultiplied pixels.

/// Red, green and blue, each from 0 to 1.
pub(super) type Rgb = [f32; 3];

/// The colour `0xrrggbb`.
pub(super) fn hex(value: u32) -> Rgb {
    [
        ((value >> 16) & 255) as f32 / 255.,
        ((value >> 8) & 255) as f32 / 255.,
        (value & 255) as f32 / 255.,
    ]
}

/// How much of the pixel at (x, y) a rounded rectangle covers.
pub(super) fn rounded(x: f32, y: f32, rect: [f32; 4], radius: f32) -> f32 {
    let [left, top, right, bottom] = rect;
    let (hw, hh) = ((right - left) / 2., (bottom - top) / 2.);
    let radius = radius.min(hw).min(hh).max(0.);
    let qx = (x - (left + hw)).abs() - (hw - radius);
    let qy = (y - (top + hh)).abs() - (hh - radius);
    let distance = if qx > 0. && qy > 0. {
        (qx * qx + qy * qy).sqrt()
    } else {
        qx.max(qy)
    } - radius;
    (0.5 - distance).clamp(0., 1.)
}

/// Paints `color` at `a` over a premultiplied pixel.
pub(super) fn blend(pixel: &mut [f32; 4], color: Rgb, a: f32) {
    if a <= 0. {
        return;
    }
    for channel in 0..3 {
        pixel[channel] = color[channel] * a + pixel[channel] * (1. - a);
    }
    pixel[3] = a + pixel[3] * (1. - a);
}
