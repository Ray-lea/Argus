//! Stretches hatched in a curve's texture, with their names (`TimePlot::hatch`):
//! the history page's gaps while its window glides. Laid out on the page,
//! they moved over the curve every frame, and the renderer rebuilt or gave up
//! the chart's composition each time; in the texture they move with it.
use super::*;
use std::hash::{Hash, Hasher};

/// The page's hatching, `gpui::pattern_slash(color, 1., 6.)`, as the quad
/// shader draws it (`shaders.hlsl`, the pattern background): lines at 45°,
/// `STRIPE` device pixels thick every `STRIPE + 6` measured straight down,
/// from the band's top left corner. Encoding the two sizes in one float
/// leaves the stripe a little thicker than 1.
const STRIPE: f64 = (255. * 65_535. + 1_530.) / 65_535. / 255.;
const STRIPE_HEIGHT: f64 = STRIPE + 6.;

/// Stretches of a plot's time, hatched, some named in their middle.
pub(in crate::frontend) struct Hatch {
    /// Each stretch's start and end, in the plot's time.
    pub(in crate::frontend) bands: Vec<(f64, f64)>,
    /// The hatching's colour, at the opacity of its lines' cores.
    pub(in crate::frontend) color: Hsla,
    /// The display's scale factor: the hatching keeps to its pixels, as the
    /// page's does.
    pub(in crate::frontend) scale: f32,
    pub(in crate::frontend) labels: Vec<HatchLabel>,
}

/// A name drawn in a hatched stretch, clipped to it.
pub(in crate::frontend) struct HatchLabel {
    /// The stretch it is clipped to, in the plot's time.
    pub(in crate::frontend) band: (f64, f64),
    /// The time its middle is at.
    pub(in crate::frontend) at: f64,
    /// How far its baseline sits below the plot's middle, logical pixels:
    /// a line centred in the plot's height, as a centred text box sets it.
    pub(in crate::frontend) lift: f32,
    pub(in crate::frontend) image: Arc<LabelImage>,
}

/// A line of text set as the interface sets its own, alone in an image of
/// the display's pixels (premultiplied RGBA, in its colour).
pub(in crate::frontend) struct LabelImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    /// The text's left end on its baseline, in the image's pixels.
    origin: [f32; 2],
    /// How far the text runs across, device pixels.
    pub(in crate::frontend) advance: f32,
    key: u64,
}

impl Hash for Hatch {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for (from, to) in &self.bands {
            from.to_bits().hash(state);
            to.to_bits().hash(state);
        }
        for value in [
            self.color.h,
            self.color.s,
            self.color.l,
            self.color.a,
            self.scale,
        ] {
            value.to_bits().hash(state);
        }
        for label in &self.labels {
            label.band.0.to_bits().hash(state);
            label.band.1.to_bits().hash(state);
            label.at.to_bits().hash(state);
            label.lift.to_bits().hash(state);
            label.image.key.hash(state);
        }
    }
}

impl Hatch {
    /// Whether it draws anything.
    pub(super) fn is_empty(&self) -> bool {
        self.bands.is_empty() && self.labels.is_empty()
    }
}

thread_local! {
    /// The label images made lately, by text, family, size and colour: a
    /// window gliding asks for the same few on every frame.
    static LABELS: RefCell<Vec<Arc<LabelImage>>> = const { RefCell::new(Vec::new()) };
}
const KEPT_LABELS: usize = 8;

/// `text` set in the interface's family at `size`, in `color`, as an image
/// in the window's pixels; None where the system cannot set it.
pub(in crate::frontend) fn label_image(
    text: &str,
    size: Pixels,
    color: Hsla,
    window: &Window,
    cx: &App,
) -> Option<Arc<LabelImage>> {
    let family = cx.theme().font_family.clone();
    let device = f32::from(size) * window.scale_factor();
    let rgba: Rgba = color.into();
    let key = super::hash_of((
        text,
        family.as_ref(),
        argus_core::i18n::locale().tag(),
        device.to_bits(),
        [rgba.r, rgba.g, rgba.b, rgba.a].map(f32::to_bits),
    ));
    if let Some(found) = LABELS.with_borrow(|kept| kept.iter().find(|i| i.key == key).cloned()) {
        return Some(found);
    }
    let image = Arc::new(set_text(text, &family, device, rgba, key)?);
    LABELS.with_borrow_mut(|kept| {
        if kept.len() >= KEPT_LABELS {
            kept.remove(0);
        }
        kept.push(image.clone());
    });
    Some(image)
}

#[cfg(target_os = "windows")]
fn set_text(text: &str, family: &str, size: f32, color: Rgba, key: u64) -> Option<LabelImage> {
    let image = crate::shell::text_image(text, family, size, [color.r, color.g, color.b])?;
    let mut pixels = image.pixels;
    if color.a < 1. {
        for byte in &mut pixels {
            *byte = (f32::from(*byte) * color.a + 0.5) as u8;
        }
    }
    Some(LabelImage {
        width: image.width,
        height: image.height,
        pixels,
        origin: image.origin,
        advance: image.advance,
        key,
    })
}

#[cfg(not(target_os = "windows"))]
fn set_text(_: &str, _: &str, _: f32, _: Rgba, _: u64) -> Option<LabelImage> {
    None
}

/// How opaque the page's hatching is at `along` device pixels from its
/// band's top left corner, measured across and down added together.
fn stripe(along: f64) -> f32 {
    let axis = std::f64::consts::FRAC_1_SQRT_2;
    let period = STRIPE_HEIGHT * axis;
    let threshold = period * (STRIPE / STRIPE_HEIGHT) / 2.;
    let pattern = (along * axis).rem_euclid(period);
    let distance = pattern.min(period - pattern) - threshold;
    (0.5 - distance).clamp(0., 1.) as f32
}

/// How much of texel column `column` lies between `left` and `right`.
fn covered(column: usize, (left, right): (f64, f64)) -> f32 {
    let column = column as f64;
    ((column + 1.).min(right) - column.max(left)).clamp(0., 1.) as f32
}

/// Paints `color` (premultiplied) at `alpha` over a premultiplied RGBA pixel.
fn blend(pixel: &mut [u8], color: [f32; 4], alpha: f32) {
    if alpha <= 0. {
        return;
    }
    for (channel, value) in pixel.iter_mut().zip(color) {
        let below = f32::from(*channel);
        *channel = (value * 255. * alpha + below * (1. - color[3] * alpha) + 0.5) as u8;
    }
}

/// Where the plot's times and rows fall in a texture's texels.
pub(super) struct Texels {
    /// The plot's time at its left edge, and the time across its width.
    pub(super) start: f64,
    pub(super) span: f64,
    /// The plot's width and height, logical pixels.
    pub(super) width: f32,
    pub(super) height: f32,
    /// The texture's left edge from the plot's, logical pixels.
    pub(super) left: f32,
    /// Texels per logical pixel.
    pub(super) density: f32,
    /// Whether the texture holds its time window right to left.
    pub(super) mirrored: bool,
}

impl Texels {
    /// The texel column (fractional) at time `at`.
    fn column(&self, at: f64) -> f64 {
        let across = (at - self.start) / self.span * f64::from(self.width);
        let across = if self.mirrored {
            f64::from(self.width) - across
        } else {
            across
        };
        (across - f64::from(self.left)) * f64::from(self.density)
    }
}

/// Draws `hatch` into `pixels`, premultiplied RGBA rows of a texture
/// `columns` wide, starting at texel row `first`: under the series, as the
/// page laid the stretches out under the curve.
pub(super) fn paint(hatch: &Hatch, at: &Texels, pixels: &mut [u8], columns: u32, first: usize) {
    let columns = columns as usize;
    if columns == 0 {
        return;
    }
    let rows = pixels.len() / (columns * 4);
    let density = f64::from(at.density);
    let scale = f64::from(hatch.scale);
    let color: Rgba = hatch.color.into();
    let premultiplied = [
        color.r * color.a,
        color.g * color.a,
        color.b * color.a,
        color.a,
    ];
    // The band's rows: the plot's height.
    let bottom = (f64::from(at.height) * density).ceil() as usize;
    // Where the pattern is read for a texel: at the centre of the device
    // pixel it makes up, where whole texels make one (a supersampled
    // texture), as the page's shader reads it at pixel centres; at its own
    // centre otherwise. Read at each texel's centre, the lines' cores came
    // out a fifth fainter once the texels were averaged.
    let per_pixel = density / scale;
    let whole = (per_pixel - per_pixel.round()).abs() < 1e-3 && per_pixel >= 1.5;
    let centre = |texel: usize| {
        if whole {
            let block = per_pixel.round();
            ((texel as f64 / block).floor() + 0.5) * block
        } else {
            texel as f64 + 0.5
        }
    };
    for &(from, to) in &hatch.bands {
        // A stretch runs left to right, unless the texture mirrors its time.
        let (a, b) = (at.column(from), at.column(to));
        let edges = (a.min(b), a.max(b));
        let first_column = edges.0.floor().max(0.) as usize;
        let end_column = (edges.1.ceil().max(0.) as usize).min(columns);
        if first_column >= end_column {
            continue;
        }
        for row in 0..rows.min(bottom.saturating_sub(first)) {
            // Device pixels down from the band's top.
            let down = centre(first + row) / density * scale;
            let line = &mut pixels[row * columns * 4..(row + 1) * columns * 4];
            for column in first_column..end_column {
                let across = (centre(column) - edges.0) / density * scale;
                let alpha = covered(column, edges) * stripe(across + down);
                blend(&mut line[column * 4..column * 4 + 4], premultiplied, alpha);
            }
        }
    }
    for label in &hatch.labels {
        stamp(label, hatch.scale, at, pixels, columns, first);
    }
}

/// Draws a label's image centred at its time, its baseline on a whole device
/// row, clipped to its stretch and the plot.
fn stamp(
    label: &HatchLabel,
    scale: f32,
    at: &Texels,
    pixels: &mut [u8],
    columns: usize,
    first: usize,
) {
    let image = &label.image;
    let rows = pixels.len() / (columns * 4);
    // Texels per image pixel.
    let k = f64::from(at.density / scale);
    let middle = at.column(label.at);
    let left = (middle - (f64::from(image.origin[0]) + f64::from(image.advance) / 2.) * k).round();
    let baseline = ((at.height / 2. + label.lift) * scale).round();
    let top = (f64::from(baseline - image.origin[1]) * k).round();
    let (a, b) = (at.column(label.band.0), at.column(label.band.1));
    let edges = (a.min(b), a.max(b));
    let bottom = (f64::from(at.height) * f64::from(at.density)).ceil();
    let clip_left = left.max(edges.0.floor()).max(0.) as usize;
    let clip_right = (left + f64::from(image.width) * k)
        .min(edges.1.ceil())
        .min(columns as f64)
        .max(0.) as usize;
    let clip_top = (top.max(0.) as usize).max(first);
    let clip_bottom =
        ((top + f64::from(image.height) * k).min(bottom).max(0.) as usize).min(first + rows);
    let whole = (k - k.round()).abs() < 1e-3 && k >= 1.;
    let sample = |x: f64, y: f64| -> [f32; 4] {
        // Image pixels across and down from its corner, at the texel's centre.
        let read = |x: i64, y: i64| -> [f32; 4] {
            if x < 0 || y < 0 || x >= i64::from(image.width) || y >= i64::from(image.height) {
                return [0.; 4];
            }
            let at = ((y as usize) * image.width as usize + x as usize) * 4;
            let p = &image.pixels[at..at + 4];
            [p[0], p[1], p[2], p[3]].map(|v| f32::from(v) / 255.)
        };
        if whole {
            return read(x.floor() as i64, y.floor() as i64);
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = ((x - x0) as f32, (y - y0) as f32);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let mix =
            |a: [f32; 4], b: [f32; 4], t: f32| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        mix(
            mix(read(x0, y0), read(x0 + 1, y0), fx),
            mix(read(x0, y0 + 1), read(x0 + 1, y0 + 1), fx),
            fy,
        )
    };
    for texel_row in clip_top..clip_bottom {
        let y = (texel_row as f64 + 0.5 - top) / k;
        let line =
            &mut pixels[(texel_row - first) * columns * 4..(texel_row - first + 1) * columns * 4];
        for column in clip_left..clip_right {
            let x = (column as f64 + 0.5 - left) / k;
            let source = sample(x, y);
            let alpha = covered(column, edges);
            if source[3] <= 0. || alpha <= 0. {
                continue;
            }
            // Premultiplied already: blend the colour at full strength.
            let pixel = &mut line[column * 4..column * 4 + 4];
            for (channel, value) in pixel.iter_mut().zip(source) {
                let below = f32::from(*channel);
                *channel = (value * 255. * alpha + below * (1. - source[3] * alpha) + 0.5) as u8;
            }
        }
    }
}

/// The texel columns a hatch covers in a texture of the plot's time window
/// `time`, logical pixels from the plot's left edge.
pub(super) fn reach(hatch: &Hatch, time: (f64, f64), x: impl Fn(f64) -> f32) -> Option<(f32, f32)> {
    let mut reach: Option<(f32, f32)> = None;
    for &(from, to) in hatch
        .bands
        .iter()
        .chain(hatch.labels.iter().map(|label| &label.band))
    {
        if to <= time.0 || from >= time.1 || to <= from {
            continue;
        }
        let (a, b) = (x(from), x(to));
        reach = Some(reach.map_or((a, b), |(l, r)| (l.min(a), r.max(b))));
    }
    reach
}

#[cfg(test)]
mod tests {
    use super::{Hatch, HatchLabel, LabelImage, Texels, covered, paint, stripe};
    use gpui_kit::gpui::hsla;
    use std::sync::Arc;

    fn texels(density: f32) -> Texels {
        Texels {
            start: 0.,
            span: 100.,
            width: 100.,
            height: 20.,
            left: 0.,
            density,
            mirrored: false,
        }
    }

    #[test]
    fn stripes_repeat_every_seven_device_pixels_at_the_shaders_peak() {
        let peak = stripe(0.);
        assert!((peak - (0.5 + std::f32::consts::FRAC_1_SQRT_2 / 2.)).abs() < 1e-3);
        assert!((stripe(super::STRIPE_HEIGHT) - peak).abs() < 1e-4);
        assert_eq!(stripe(3.5), 0.);
    }

    #[test]
    fn band_edges_cover_part_of_a_texel() {
        assert_eq!(covered(3, (3.25, 10.)), 0.75);
        assert_eq!(covered(9, (3.25, 9.5)), 0.5);
        assert_eq!(covered(12, (3.25, 9.5)), 0.);
    }

    fn hatch(bands: Vec<(f64, f64)>, labels: Vec<HatchLabel>) -> Hatch {
        Hatch {
            bands,
            color: hsla(0., 0., 0.5, 0.22),
            scale: 1.,
            labels,
        }
    }

    fn alpha(pixels: &[u8], columns: usize, x: usize, y: usize) -> u8 {
        pixels[(y * columns + x) * 4 + 3]
    }

    #[test]
    fn hatching_stays_inside_its_band_and_follows_the_device_grid() {
        let at = texels(1.);
        let mut pixels = vec![0u8; 100 * 20 * 4];
        paint(
            &hatch(vec![(20., 40.)], Vec::new()),
            &at,
            &mut pixels,
            100,
            0,
        );
        for y in 0..20 {
            for x in (0..20).chain(40..100) {
                assert_eq!(alpha(&pixels, 100, x, y), 0, "outside at {x},{y}");
            }
        }
        // As the shader, at pixel centres: the lines' cores where a pixel's
        // centre is 7 px (across and down added) from the band's corner,
        // running "/", and the next 7 px on.
        let line = |x: usize, y: usize| alpha(&pixels, 100, x, y);
        for (x, y) in [(6, 0), (5, 1), (0, 6), (13, 0), (12, 1)] {
            assert!(line(20 + x, y) > 40, "core at {x},{y}");
        }
        for (x, y) in [(3, 0), (9, 1), (0, 0)] {
            assert!(line(20 + x, y) < 10, "between at {x},{y}");
        }
    }

    #[test]
    fn a_supersampled_texture_repeats_each_device_pixels_value() {
        let band = || hatch(vec![(20., 40.)], Vec::new());
        let mut coarse = vec![0u8; 100 * 20 * 4];
        paint(&band(), &texels(1.), &mut coarse, 100, 0);
        let mut dense = vec![0u8; 200 * 40 * 4];
        paint(&band(), &texels(2.), &mut dense, 200, 0);
        for y in 0..20 {
            for x in 20..40 {
                let device = alpha(&coarse, 100, x, y);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    assert_eq!(
                        alpha(&dense, 200, 2 * x + dx, 2 * y + dy),
                        device,
                        "{x},{y}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_texture_band_draws_the_rows_from_its_first() {
        let at = texels(2.);
        let whole = {
            let mut pixels = vec![0u8; 200 * 40 * 4];
            paint(
                &hatch(vec![(10., 60.)], Vec::new()),
                &at,
                &mut pixels,
                200,
                0,
            );
            pixels
        };
        let mut lower = vec![0u8; 200 * 15 * 4];
        paint(
            &hatch(vec![(10., 60.)], Vec::new()),
            &at,
            &mut lower,
            200,
            25,
        );
        assert_eq!(&whole[25 * 200 * 4..], &lower[..]);
    }

    #[test]
    fn a_label_is_centred_on_its_time_and_clipped_to_its_band() {
        // A solid 10 × 4 block, its baseline 3 rows down.
        let image = LabelImage {
            width: 12,
            height: 6,
            pixels: (0..12 * 6)
                .flat_map(|i| {
                    let (x, y) = (i % 12, i / 12);
                    let on = (1..11).contains(&x) && (1..5).contains(&y);
                    [if on { 255 } else { 0 }; 4]
                })
                .collect(),
            origin: [1., 4.],
            advance: 10.,
            key: 1,
        };
        let label = |at: f64, band: (f64, f64)| HatchLabel {
            band,
            at,
            lift: 0.,
            image: Arc::new(LabelImage {
                pixels: image.pixels.clone(),
                ..image
            }),
        };
        let at = texels(1.);
        let mut pixels = vec![0u8; 100 * 20 * 4];
        paint(
            &hatch(Vec::new(), vec![label(50., (0., 100.))]),
            &at,
            &mut pixels,
            100,
            0,
        );
        // Baseline at the middle row (10); the block's rows 1–4 sit at 7–10.
        let lit = |x, y| alpha(&pixels, 100, x, y) == 255;
        assert!(lit(45, 7) && lit(54, 10));
        assert!(!lit(44, 7) && !lit(55, 7) && !lit(50, 6) && !lit(50, 11));
        let mut clipped = vec![0u8; 100 * 20 * 4];
        paint(
            &hatch(Vec::new(), vec![label(50., (48., 100.))]),
            &at,
            &mut clipped,
            100,
            0,
        );
        assert_eq!(alpha(&clipped, 100, 47, 8), 0);
        assert_eq!(alpha(&clipped, 100, 48, 8), 255);
        // At twice the density each image pixel takes two texels each way.
        let at = texels(2.);
        let mut dense = vec![0u8; 200 * 40 * 4];
        paint(
            &hatch(Vec::new(), vec![label(50., (0., 100.))]),
            &at,
            &mut dense,
            200,
            0,
        );
        let lit = |x, y| alpha(&dense, 200, x, y) == 255;
        assert!(lit(90, 14) && lit(109, 21));
        assert!(!lit(89, 14) && !lit(110, 14) && !lit(100, 13) && !lit(100, 22));
    }
}
