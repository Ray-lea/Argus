//! Tight glyph shadow for taskbar monitor text over transparent or bright
//! taskbars.
//!
//! Uses a 1 px soft-octagon dilation (cardinal neighbors at full weight,
//! diagonals at 1/sqrt(2)) to hug thin glyph strokes without blocky corners,
//! a separable `[1, 2, 1] / 4` blur to feather the contour, and a `+1 px`
//! downward drop at `220 / 256` strength to ground each glyph. Dark ink
//! receives a contrasting light halo instead of a black shadow so both light
//! and dark text stay legible over transparent or busy taskbars.

use super::super::pixels::{Rgb, blend};

/// Relative sRGB luminance above which text ink uses a dark shadow rather than
/// a light halo. All built-in dark-taskbar tones sit at >= 0.54 and all
/// light-taskbar tones sit at <= 0.50.
const LIGHT_INK_THRESHOLD: f32 = 0.52;
const DIAGONAL_WEIGHT: f32 = std::f32::consts::FRAC_1_SQRT_2;
const DROP_RATIO: f32 = 220.0 / 256.0;
const DARK_SHADOW_STRENGTH: f32 = 0.78;
const LIGHT_HALO_STRENGTH: f32 = 0.72;
const BLACK: Rgb = [0.0, 0.0, 0.0];
const WHITE: Rgb = [1.0, 1.0, 1.0];

/// Reusable alpha planes for taskbar text shadow rendering.
/// Kept empty while text shadow is disabled so the default path allocates nothing.
#[derive(Default)]
pub(super) struct ShadowScratch {
    dark_src: Vec<f32>,
    light_src: Vec<f32>,
    tmp_a: Vec<f32>,
    tmp_b: Vec<f32>,
    has_dark: bool,
    has_light: bool,
    dark_rows: (usize, usize),
    light_rows: (usize, usize),
}

impl ShadowScratch {
    pub(super) fn clear(&mut self) {
        if self.dark_src.capacity() > 0 {
            self.dark_src = Vec::new();
        }
        if self.light_src.capacity() > 0 {
            self.light_src = Vec::new();
        }
        if self.tmp_a.capacity() > 0 {
            self.tmp_a = Vec::new();
        }
        if self.tmp_b.capacity() > 0 {
            self.tmp_b = Vec::new();
        }
        self.has_dark = false;
        self.has_light = false;
        self.dark_rows = (usize::MAX, 0);
        self.light_rows = (usize::MAX, 0);
    }

    pub(super) fn begin(&mut self) {
        self.has_dark = false;
        self.has_light = false;
        self.dark_rows = (usize::MAX, 0);
        self.light_rows = (usize::MAX, 0);
    }

    /// Returns the source coverage plane for `color`, lazily zero-initializing
    /// only the polarity actually used in this frame.
    pub(super) fn plane_for(
        &mut self,
        color: Rgb,
        len: usize,
    ) -> (&mut [f32], &mut (usize, usize)) {
        if uses_dark_shadow(color) {
            if !self.has_dark {
                self.dark_src.clear();
                self.dark_src.resize(len, 0.0);
                self.has_dark = true;
            }
            (&mut self.dark_src, &mut self.dark_rows)
        } else {
            if !self.has_light {
                self.light_src.clear();
                self.light_src.resize(len, 0.0);
                self.has_light = true;
            }
            (&mut self.light_src, &mut self.light_rows)
        }
    }

    /// Filters accumulated glyph coverage and composites the resulting
    /// premultiplied shadow onto `pixels` before the text runs are drawn.
    pub(super) fn composite(&mut self, pixels: &mut [[f32; 4]], width: i32, scale: f32) {
        let width = usize::try_from(width).unwrap_or(0);
        if width == 0 || pixels.is_empty() || (!self.has_dark && !self.has_light) {
            return;
        }
        let height = pixels.len() / width;
        if height == 0 {
            return;
        }
        let len = width * height;
        let passes = if scale >= 1.75 { 2 } else { 1 };
        let drop_y = scale.round().clamp(1.0, 2.0) as usize;
        if self.has_dark && self.dark_rows.0 < self.dark_rows.1 {
            self.tmp_a.resize(len, 0.0);
            self.tmp_b.resize(len, 0.0);
            composite_plane(
                &mut self.dark_src,
                &mut self.tmp_a,
                &mut self.tmp_b,
                pixels,
                width,
                height,
                self.dark_rows,
                passes,
                drop_y,
                BLACK,
                DARK_SHADOW_STRENGTH,
            );
        }
        if self.has_light && self.light_rows.0 < self.light_rows.1 {
            self.tmp_a.resize(len, 0.0);
            self.tmp_b.resize(len, 0.0);
            composite_plane(
                &mut self.light_src,
                &mut self.tmp_a,
                &mut self.tmp_b,
                pixels,
                width,
                height,
                self.light_rows,
                passes,
                drop_y,
                WHITE,
                LIGHT_HALO_STRENGTH,
            );
        }
    }
}

/// Whether text drawn in `color` should cast a dark shadow (true) or a light
/// halo (false).
pub(super) fn uses_dark_shadow([r, g, b]: Rgb) -> bool {
    0.2126 * r + 0.7152 * g + 0.0722 * b >= LIGHT_INK_THRESHOLD
}

#[allow(clippy::too_many_arguments)]
fn composite_plane(
    src: &mut [f32],
    tmp_a: &mut [f32],
    tmp_b: &mut [f32],
    pixels: &mut [[f32; 4]],
    width: usize,
    height: usize,
    (min_y, max_y): (usize, usize),
    passes: usize,
    drop_y: usize,
    color: Rgb,
    strength: f32,
) {
    let mut cur_min = min_y.min(height);
    let mut cur_max = max_y.min(height);
    if cur_min >= cur_max {
        return;
    }

    for pass in 0..passes {
        let dil_min = cur_min.saturating_sub(1);
        let dil_max = (cur_max + 1).min(height);
        dilate_octagon(src, tmp_a, width, cur_min, cur_max, dil_min, dil_max);

        blur_horizontal(tmp_a, tmp_b, width, dil_min, dil_max);

        let blur_min = dil_min.saturating_sub(1);
        let blur_max = (dil_max + 1).min(height);
        blur_vertical(tmp_b, tmp_a, width, dil_min, dil_max, blur_min, blur_max);

        cur_min = blur_min;
        cur_max = blur_max;
        if pass + 1 < passes {
            let start = cur_min * width;
            let end = cur_max * width;
            src[start..end].copy_from_slice(&tmp_a[start..end]);
        }
    }

    let out_min = cur_min;
    let out_max = (cur_max + drop_y).min(height);
    for y in out_min..out_max {
        let row = y * width;
        let has_tight = y < cur_max;
        let has_drop = y >= drop_y && (y - drop_y) >= cur_min && (y - drop_y) < cur_max;
        let drop_row = y.saturating_sub(drop_y) * width;
        for x in 0..width {
            let tight = if has_tight { tmp_a[row + x] } else { 0.0 };
            let drop = if has_drop {
                tmp_a[drop_row + x] * DROP_RATIO
            } else {
                0.0
            };
            let alpha = (tight.max(drop) * strength).clamp(0.0, 1.0);
            if alpha > 0.0 {
                blend(&mut pixels[row + x], color, alpha);
            }
        }
    }
}

fn dilate_octagon(
    src: &[f32],
    dst: &mut [f32],
    width: usize,
    src_min: usize,
    src_max: usize,
    y_min: usize,
    y_max: usize,
) {
    for y in y_min..y_max {
        let row = y * width;
        let has_center = y >= src_min && y < src_max;
        let has_up = y > src_min && y <= src_max;
        let has_down = y + 1 >= src_min && y + 1 < src_max;
        let up_row = if has_up { row - width } else { 0 };
        let down_row = if has_down { row + width } else { 0 };
        for x in 0..width {
            let has_left = x > 0;
            let has_right = x + 1 < width;
            let mut value = 0.0f32;
            if has_center {
                value = src[row + x];
                if has_left {
                    value = value.max(src[row + x - 1]);
                }
                if has_right {
                    value = value.max(src[row + x + 1]);
                }
            }
            if has_up {
                value = value.max(src[up_row + x]);
                if has_left {
                    value = value.max(src[up_row + x - 1] * DIAGONAL_WEIGHT);
                }
                if has_right {
                    value = value.max(src[up_row + x + 1] * DIAGONAL_WEIGHT);
                }
            }
            if has_down {
                value = value.max(src[down_row + x]);
                if has_left {
                    value = value.max(src[down_row + x - 1] * DIAGONAL_WEIGHT);
                }
                if has_right {
                    value = value.max(src[down_row + x + 1] * DIAGONAL_WEIGHT);
                }
            }
            dst[row + x] = value;
        }
    }
}

fn blur_horizontal(src: &[f32], dst: &mut [f32], width: usize, y_min: usize, y_max: usize) {
    for y in y_min..y_max {
        let row = y * width;
        for x in 0..width {
            let left = if x > 0 { src[row + x - 1] } else { 0.0 };
            let right = if x + 1 < width { src[row + x + 1] } else { 0.0 };
            dst[row + x] = (left + 2.0 * src[row + x] + right) * 0.25;
        }
    }
}

fn blur_vertical(
    src: &[f32],
    dst: &mut [f32],
    width: usize,
    src_min: usize,
    src_max: usize,
    y_min: usize,
    y_max: usize,
) {
    for y in y_min..y_max {
        let row = y * width;
        let has_center = y >= src_min && y < src_max;
        let has_up = y > src_min && y <= src_max;
        let has_down = y + 1 >= src_min && y + 1 < src_max;
        let up_row = if has_up { row - width } else { 0 };
        let down_row = if has_down { row + width } else { 0 };
        for x in 0..width {
            let center = if has_center { src[row + x] } else { 0.0 };
            let up = if has_up { src[up_row + x] } else { 0.0 };
            let down = if has_down { src[down_row + x] } else { 0.0 };
            dst[row + x] = (up + 2.0 * center + down) * 0.25;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ShadowScratch, uses_dark_shadow};
    use crate::shell::pixels::hex;

    #[test]
    fn built_in_dark_and_light_tones_pick_contrasting_shadow_polarity() {
        for dark_tone in [
            0xffffff, 0xf4b446, 0xff6b6b, 0x46cff4, 0x9b8cff, 0xff7aa8, 0x8eb2ff, 0x4fd18b,
            0xa3d65c,
        ] {
            assert!(uses_dark_shadow(hex(dark_tone)), "{dark_tone:#08x}");
        }
        for light_tone in [
            0x1a1a1a, 0xc27a00, 0xc42b1c, 0x0a8bbd, 0x6a52ec, 0xd6336c, 0x3a6fd6, 0x1f9d55,
            0x4f8a10,
        ] {
            assert!(!uses_dark_shadow(hex(light_tone)), "{light_tone:#08x}");
        }
    }

    #[test]
    fn octagon_halo_and_gravity_drop_stay_premultiplied_and_directional() {
        let (w, h) = (15i32, 15i32);
        let len = (w * h) as usize;
        let mut scratch = ShadowScratch::default();
        scratch.begin();
        let (plane, rows) = scratch.plane_for(hex(0xffffff), len);
        plane[(7 * w + 7) as usize] = 1.0;
        *rows = (7, 8);

        let mut pixels = vec![[0.0f32; 4]; len];
        scratch.composite(&mut pixels, w, 1.0);

        let at = |x: i32, y: i32| pixels[(y * w + x) as usize];
        // Cardinal neighbors get a crisp dark shadow with pure black RGB.
        assert_eq!(at(6, 7)[0..3], [0.0, 0.0, 0.0]);
        assert!(at(6, 7)[3] > 0.35);
        assert!((at(6, 7)[3] - at(8, 7)[3]).abs() < 1e-6);
        // Gravity drop strengthens pixels directly below the glyph vs above.
        assert!(at(7, 8)[3] > at(7, 6)[3]);
        assert!(at(7, 9)[3] > at(7, 5)[3]);
        // Tight reach: far pixels stay untouched.
        assert_eq!(at(0, 0)[3], 0.0);
        assert_eq!(at(14, 14)[3], 0.0);

        // Light halo for dark ink produces valid premultiplied white (r=g=b=a).
        scratch.begin();
        let (plane, rows) = scratch.plane_for(hex(0x1a1a1a), len);
        plane[(7 * w + 7) as usize] = 1.0;
        *rows = (7, 8);
        let mut light_pixels = vec![[0.0f32; 4]; len];
        scratch.composite(&mut light_pixels, w, 1.0);
        let halo = light_pixels[(8 * w + 7) as usize];
        assert!(halo[3] > 0.35);
        for channel in 0..3 {
            assert!((halo[channel] - halo[3]).abs() < 1e-6);
        }

        // Clearing releases backing memory.
        scratch.clear();
        assert_eq!(scratch.dark_src.capacity(), 0);
        assert_eq!(scratch.light_src.capacity(), 0);
    }

    #[test]
    fn reused_scratch_never_leaks_stale_rows_across_frames() {
        let (w, h) = (16i32, 24i32);
        let len = (w * h) as usize;
        for scale in [1.0f32, 2.0f32] {
            let mut reused = ShadowScratch::default();
            // Frame 1: full-height coverage fills every row of the scratch buffers.
            reused.begin();
            let (plane, rows) = reused.plane_for(hex(0xffffff), len);
            plane.fill(1.0);
            *rows = (0, h as usize);
            let mut warm = vec![[0.0f32; 4]; len];
            reused.composite(&mut warm, w, scale);

            // Frame 2: narrow band in the middle (both dark & light polarity) must
            // match a brand-new ShadowScratch bit-for-bit.
            for ink in [hex(0xffffff), hex(0x1a1a1a)] {
                reused.begin();
                let (plane, rows) = reused.plane_for(ink, len);
                plane[(12 * w + 8) as usize] = 1.0;
                *rows = (12, 13);
                let mut got = vec![[0.0f32; 4]; len];
                reused.composite(&mut got, w, scale);

                let mut fresh = ShadowScratch::default();
                fresh.begin();
                let (plane, rows) = fresh.plane_for(ink, len);
                plane[(12 * w + 8) as usize] = 1.0;
                *rows = (12, 13);
                let mut expected = vec![[0.0f32; 4]; len];
                fresh.composite(&mut expected, w, scale);

                assert_eq!(got, expected, "stale row leaked at scale={scale}");
            }
        }
    }
}
