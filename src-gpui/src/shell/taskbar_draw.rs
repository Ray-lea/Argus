//! The taskbar monitor drawn into premultiplied BGRA for a layered window.
//! What it shows and where, in each of the five styles, along a horizontal
//! taskbar or down a vertical one, is laid out in
//! `argus_view_logic::taskbar_layout` (no GPUI), re-exported here.
//!
//! The text is set as the interface sets its own (`gpui_platform_windows`
//! `direct_write.rs`): DirectWrite lays it out in the interface's face, with
//! tabular figures and the interface language's fallback for other scripts;
//! each glyph is sampled three times per pixel across, the samples averaged
//! into one coverage, and the coverage corrected for the display's gamma
//! and contrast before it tints the pixel. Grey-scale GDI text, which this
//! replaced, had few levels of coverage, hinted curves into steps and left
//! the coverage uncorrected: light text on a dark taskbar looked ragged and
//! soft.
pub(crate) use argus_view_logic::taskbar_layout::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, HSTRING, IUnknown, Interface, Ref, implement};

mod masks;
use masks::{Mask, RunMasks};

const MAX_PAINTER_WIDTHS: usize = 512;

fn width_cache_key(size: i32, value: bool, text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    (size, value, text).hash(&mut hasher);
    hasher.finish()
}

/// Reusable scratch buffers for `Painter::paint_into`, avoiding ~380 KiB of
/// temporary `[f32; 4]` and alpha-texture allocations on every taskbar tick.
#[derive(Default)]
pub(crate) struct PaintScratch {
    pixels: Vec<[f32; 4]>,
    backdrop: Vec<[f32; 4]>,
    samples: Vec<u8>,
}

impl PaintScratch {
    pub(crate) fn clear(&mut self) {
        self.pixels = Vec::new();
        self.backdrop = Vec::new();
        self.samples = Vec::new();
    }
}

pub(super) type Rgb = [f32; 3];

pub(super) fn hex(value: u32) -> Rgb {
    [
        ((value >> 16) & 255) as f32 / 255.,
        ((value >> 8) & 255) as f32 / 255.,
        (value & 255) as f32 / 255.,
    ]
}

/// The taskbar's colours: text as the system's own (`tray_icon`), names a
/// step quieter than values and units quieter still, amber for high
/// values and red for critical ones (the tray icon's), the fill a taskbar
/// button shows under the pointer, a tile's fill, and the devices' colours
/// as the interface's (`resources/theme.json`).
struct Colors {
    ink: Rgb,
    high: Rgb,
    critical: Rgb,
    name: f32,
    unit: f32,
    hover: (Rgb, f32),
    tile: f32,
    /// A capsule's fill.
    pill: f32,
    /// A curve's fill and line.
    curve: (f32, f32),
    light: bool,
}

fn colors(light: bool) -> Colors {
    if light {
        Colors {
            ink: hex(0x1a1a1a),
            high: hex(0xc27a00),
            critical: hex(0xc42b1c),
            name: 0.72,
            unit: 0.6,
            hover: (hex(0x000000), 0.05),
            tile: 0.045,
            pill: 0.06,
            curve: (0.16, 0.8),
            light,
        }
    } else {
        Colors {
            ink: hex(0xffffff),
            high: hex(0xf4b446),
            critical: hex(0xff6b6b),
            name: 0.78,
            unit: 0.6,
            hover: (hex(0xffffff), 0.08),
            tile: 0.06,
            pill: 0.085,
            curve: (0.22, 0.9),
            light,
        }
    }
}

impl Colors {
    fn tone(&self, tone: Tone) -> Rgb {
        let [dark, light] = match tone {
            Tone::Plain => return self.ink,
            Tone::Cpu => [0x46cff4, 0x0a8bbd],
            Tone::Memory => [0x9b8cff, 0x6a52ec],
            Tone::Gpu => [0xff7aa8, 0xd6336c],
            Tone::Disk => [0xf4b446, 0xc27a00],
            Tone::Network => [0x4fd18b, 0x1f9d55],
            Tone::Battery => [0xa3d65c, 0x4f8a10],
        };
        hex(if self.light { light } else { dark })
    }

    fn paint(&self, paint: Paint) -> Rgb {
        match paint {
            Paint::Ink => self.ink,
            Paint::Monochrome => hex(if self.light { 0x000000 } else { 0xffffff }),
            Paint::Custom([r, g, b]) => [
                f32::from(r) / 255.,
                f32::from(g) / 255.,
                f32::from(b) / 255.,
            ],
            Paint::High => self.high,
            Paint::Critical => self.critical,
            Paint::Tone(tone) => self.tone(tone),
        }
    }

    fn shade(&self, shade: Shade) -> f32 {
        match shade {
            Shade::Full => 1.,
            Shade::Name => self.name,
            Shade::Unit => self.unit,
        }
    }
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

/// Resolves the RGB color of the optional background card.
/// `Theme` aligns with the monitor floor colors in `resources/theme.json`.
fn background_rgb(background: &Background, light: bool) -> (Rgb, bool) {
    let rgb = match background.mode {
        argus_core::monitors::TaskbarBackgroundColorMode::Theme => {
            hex(if light { 0xececef } else { 0x1d1e21 })
        }
        argus_core::monitors::TaskbarBackgroundColorMode::Dark => hex(0x18181b),
        argus_core::monitors::TaskbarBackgroundColorMode::Light => hex(0xf4f4f5),
        argus_core::monitors::TaskbarBackgroundColorMode::Custom => [
            f32::from(background.color[0]) / 255.,
            f32::from(background.color[1]) / 255.,
            f32::from(background.color[2]) / 255.,
        ],
    };
    let card_is_light = color_brightness(rgb) >= 0.55;
    (rgb, card_is_light)
}

/// Resolves the foreground light/dark palette from the composited surface
/// luminance of the optional background card over the underlying taskbar
/// ground (`gdi_icon::taskbar_color`). Zero-opacity or disabled cards keep
/// the taskbar's own theme.
fn effective_light(background: Option<&Background>, light: bool) -> bool {
    let Some(bg) = background.filter(|bg| bg.opacity > 0) else {
        return light;
    };
    let alpha = f32::from(bg.opacity.min(100)) / 100.;
    let (card_rgb, _) = background_rgb(bg, light);
    let base_rgb = hex(if light { 0xf3f3f3 } else { 0x202020 });
    let composited = [
        card_rgb[0] * alpha + base_rgb[0] * (1. - alpha),
        card_rgb[1] * alpha + base_rgb[1] * (1. - alpha),
        card_rgb[2] * alpha + base_rgb[2] * (1. - alpha),
    ];
    color_brightness(composited) >= 0.55
}

/// Draws a rounded card fill and a subtle 1 px inner border so the card
/// keeps crisp edges against transparent taskbars and bright wallpapers.
fn fill_background_card(
    pixels: &mut [[f32; 4]],
    width: i32,
    background: &Background,
    light: bool,
    scale: f32,
) {
    let alpha = f32::from(background.opacity.min(100)) / 100.;
    if alpha <= 0. {
        return;
    }
    let (card_rgb, card_is_light) = background_rgb(background, light);
    let rect = background.rect.map(|v| v as f32);
    fill(pixels, width, rect, background.radius, card_rgb, alpha);

    // Subtle 1 px inner border scaled with the card's opacity.
    let stroke = (1. * scale).max(1.);
    let inner_rect = [
        rect[0] + stroke,
        rect[1] + stroke,
        rect[2] - stroke,
        rect[3] - stroke,
    ];
    if inner_rect[2] <= inner_rect[0] || inner_rect[3] <= inner_rect[1] {
        return;
    }
    let inner_radius = (background.radius - stroke).max(0.);
    let (border_rgb, border_alpha) = if card_is_light {
        (hex(0x000000), 0.12 * alpha)
    } else {
        (hex(0xffffff), 0.14 * alpha)
    };
    let height = pixels.len() as i32 / width.max(1);
    let [left, top, right, bottom] = rect;
    for y in (top.floor() as i32).max(0)..(bottom.ceil() as i32).min(height) {
        for x in (left.floor() as i32).max(0)..(right.ceil() as i32).min(width) {
            let outer = rounded(x as f32 + 0.5, y as f32 + 0.5, rect, background.radius);
            if outer <= 0. {
                continue;
            }
            let inner = rounded(x as f32 + 0.5, y as f32 + 0.5, inner_rect, inner_radius);
            let ring = (outer - inner).clamp(0., 1.);
            if ring > 0. {
                blend(
                    &mut pixels[(y * width + x) as usize],
                    border_rgb,
                    border_alpha * ring,
                );
            }
        }
    }
}

/// Fills `rect` of premultiplied `pixels`, `width` wide, rounded.
pub(super) fn fill(
    pixels: &mut [[f32; 4]],
    width: i32,
    rect: [f32; 4],
    radius: f32,
    color: Rgb,
    alpha: f32,
) {
    let height = pixels.len() as i32 / width.max(1);
    let [left, top, right, bottom] = rect;
    for y in (top.floor() as i32).max(0)..(bottom.ceil() as i32).min(height) {
        for x in (left.floor() as i32).max(0)..(right.ceil() as i32).min(width) {
            let a = alpha * rounded(x as f32 + 0.5, y as f32 + 0.5, rect, radius);
            blend(&mut pixels[(y * width + x) as usize], color, a);
        }
    }
}

/// Fills what lights up under the pointer (`glow`) in premultiplied
/// `pixels` of a monitor `size` pixels wide and high at `scale`: each tile
/// or capsule in its own shape; a button's parts, kept clear of the
/// taskbar's edges across it as the taskbar's own buttons' fill is, as one
/// shape (`fill_joined`).
fn fill_glow(
    pixels: &mut [[f32; 4]],
    glow: &Glow,
    size: [i32; 2],
    vertical: bool,
    scale: f32,
    (color, alpha): (Rgb, f32),
) {
    let [width, height] = size.map(|v| v as f32);
    let rects = glow.rects.iter().map(|rect| rect.map(|v| v as f32));
    match glow.shape {
        Shape::Tile => {
            for rect in rects {
                fill(pixels, size[0], rect, 6. * scale, color, alpha);
            }
        }
        Shape::Pill => {
            for rect in rects {
                fill(
                    pixels,
                    size[0],
                    rect,
                    (rect[3] - rect[1]) / 2.,
                    color,
                    alpha,
                );
            }
        }
        Shape::Button => {
            let inset = (2. * scale).round();
            let rects = rects
                .map(|[left, top, right, bottom]| {
                    if vertical {
                        [left.max(inset), top, right.min(width - inset), bottom]
                    } else {
                        [left, top.max(inset), right, bottom.min(height - inset)]
                    }
                })
                .collect::<Vec<_>>();
            fill_joined(pixels, size[0], &rects, 4. * scale, color, alpha);
        }
    }
}

/// A corner of a shape `fill_joined` fills: where it is, which way its
/// cell lies from there (±1 across and down), how far it rounds, and
/// whether it is an outer corner, whose cell is in the shape, or an inner
/// one, whose cell is out of it between two that are in.
struct Corner {
    at: [f32; 2],
    toward: [f32; 2],
    radius: f32,
    outer: bool,
}

/// Fills the shape `rects` make together in premultiplied `pixels`, `width`
/// wide: rectangles on whole pixels that touch or overlap where they meet
/// (the lines of a block's readings and the gaps between them). Its outer
/// corners round `radius`, as `fill` rounds one rectangle's, and its inner
/// corners (where a row reaches past the one beside it) curve as much, so
/// that it reads as one fill rather than several.
fn fill_joined(
    pixels: &mut [[f32; 4]],
    width: i32,
    rects: &[[f32; 4]],
    radius: f32,
    color: Rgb,
    alpha: f32,
) {
    let height = pixels.len() as i32 / width.max(1);
    let Some([left, top, right, bottom]) = rects.iter().copied().reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ]
    }) else {
        return;
    };
    let inside = |x: f32, y: f32| {
        rects.iter().any(|&[left, top, right, bottom]| {
            (left..right).contains(&x) && (top..bottom).contains(&y)
        })
    };
    // The grid of every edge: each cell lies wholly in the shape or out.
    let lines = |ends: fn(&[f32; 4]) -> [f32; 2]| {
        let mut lines = rects.iter().flat_map(ends).collect::<Vec<_>>();
        lines.sort_by(f32::total_cmp);
        lines.dedup();
        lines
    };
    let (xs, ys) = (lines(|r| [r[0], r[2]]), lines(|r| [r[1], r[3]]));
    let cell = |i: isize, j: isize| {
        let (i, j) = (usize::try_from(i).ok()?, usize::try_from(j).ok()?);
        Some([*xs.get(i)?, *ys.get(j)?, *xs.get(i + 1)?, *ys.get(j + 1)?])
    };
    let filled = |i: isize, j: isize| {
        cell(i, j).is_some_and(|[left, top, right, bottom]| {
            inside((left + right) / 2., (top + bottom) / 2.)
        })
    };
    // How far the edge from the grid's point (i, j) runs on beside the cell
    // at offset (di, dj) from it (-1 or 0 each), across or down: as long as
    // the cells on its side stay as that one is (`here`, in the shape or
    // out) and those on the other side the other way.
    let run = |(i, j): (isize, isize), (di, dj): (isize, isize), here: bool, across: bool| {
        let mut length = 0.;
        for k in 0.. {
            let (side, other) = if across {
                let column = if di < 0 { i - 1 - k } else { i + k };
                ((column, j + dj), (column, j - 1 - dj))
            } else {
                let row = if dj < 0 { j - 1 - k } else { j + k };
                ((i + di, row), (i - 1 - di, row))
            };
            let Some([left, top, right, bottom]) = cell(side.0, side.1) else {
                break;
            };
            if filled(side.0, side.1) != here || filled(other.0, other.1) == here {
                break;
            }
            length += if across { right - left } else { bottom - top };
        }
        length
    };
    let mut corners = Vec::new();
    for i in 0..xs.len() as isize {
        for j in 0..ys.len() as isize {
            // The four cells around this point of the grid, by offset.
            for (di, dj) in [(-1, -1), (0, -1), (-1, 0), (0, 0)] {
                let here = filled(i + di, j + dj);
                // The cells beside it across and down, and the one facing it.
                let across = filled(i - 1 - di, j + dj);
                let down = filled(i + di, j - 1 - dj);
                let facing = filled(i - 1 - di, j - 1 - dj);
                let outer = here && !across && !down;
                let inner = !here && across && down && facing;
                if outer || inner {
                    // No more than half of either edge, as `fill` keeps a
                    // rectangle's corners apart.
                    let room = |across| run((i, j), (di, dj), here, across) / 2.;
                    let sign = |offset: isize| if offset < 0 { -1. } else { 1. };
                    corners.push(Corner {
                        at: [xs[i as usize], ys[j as usize]],
                        toward: [sign(di), sign(dj)],
                        radius: radius.min(room(true)).min(room(false)),
                        outer,
                    });
                }
            }
        }
    }
    let rows = (top.floor() as i32).max(0)..(bottom.ceil() as i32).min(height);
    for y in rows {
        for x in (left.floor() as i32).max(0)..(right.ceil() as i32).min(width) {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let mut cover = if inside(px, py) { 1f32 } else { 0. };
            for corner in &corners {
                let r = corner.radius;
                let [ax, ay] = corner.at;
                let [sx, sy] = corner.toward;
                // Within the square of the round, between the corner and
                // the round's centre?
                let (u, v) = ((px - ax) * sx, (py - ay) * sy);
                if !(0. ..=r).contains(&u) || !(0. ..=r).contains(&v) {
                    continue;
                }
                let distance = (r - u).hypot(r - v);
                cover = if corner.outer {
                    cover.min((r - distance + 0.5).clamp(0., 1.))
                } else {
                    cover.max((distance - r + 0.5).clamp(0., 1.))
                };
            }
            if cover > 0. {
                blend(&mut pixels[(y * width + x) as usize], color, alpha * cover);
            }
        }
    }
}

/// Draws `values` (0–1, oldest first) as a curve across `rect` of
/// premultiplied `pixels`, `width` wide, the area under it filled.
fn sparkline(
    pixels: &mut [[f32; 4]],
    width: i32,
    rect: [i32; 4],
    values: &[f32],
    color: Rgb,
    (fill, line): (f32, f32),
) {
    let height = pixels.len() as i32 / width.max(1);
    let [left, top, right, bottom] = rect.map(|v| v as f32);
    let count = values.len();
    if count < 2 || right - left < 2. || bottom - top < 2. {
        return;
    }
    let at = |x: f32| {
        let f = ((x - left) / (right - left)).clamp(0., 1.) * (count - 1) as f32;
        let i = (f.floor() as usize).min(count - 1);
        let j = (i + 1).min(count - 1);
        let v = values[i] + (values[j] - values[i]) * (f - i as f32);
        bottom - (bottom - top) * v.clamp(0., 1.)
    };
    for x in (rect[0]).max(0)..(rect[2]).min(width) {
        let cx = x as f32 + 0.5;
        let curve = at(cx);
        let slope = at(cx + 0.5) - at(cx - 0.5);
        let norm = (1. + slope * slope).sqrt();
        // Only a band along the line needs both coverage calculations.
        let margin = 1.15 * norm + 0.5;
        let start = rect[1].max(0);
        let end = rect[3].min(height);
        let first = start.max((curve - margin).floor() as i32);
        let solid = (curve + margin).ceil() as i32;
        for y in first..end.min(solid) {
            let cy = y as f32 + 0.5;
            let pixel = &mut pixels[(y * width + x) as usize];
            blend(pixel, color, fill * (cy - curve + 0.5).clamp(0., 1.));
            let distance = (cy - curve).abs() / norm;
            blend(pixel, color, line * (1.15 - distance).clamp(0., 1.));
        }
        for y in solid.max(start)..end {
            blend(&mut pixels[(y * width + x) as usize], color, fill);
        }
    }
}

/// How much of a curve's own strength a curve behind labels keeps: the
/// text drawn over it stays the loudest thing in its row.
const BEHIND: f32 = 0.62;

/// The weight of names and of values: values as the interface's emphasis
/// (Medium, which Segoe UI Variable draws at exactly 500 on its weight axis);
/// heavier weights fill in the digits at taskbar sizes.
const NAME_WEIGHT: f32 = 400.;
const VALUE_WEIGHT: f32 = 500.;

/// The faces tried in turn after the one chosen (`TaskbarMonitor::font`), as
/// the interface's (`resources/theme.json` `fonts.sans`); Chinese, Japanese
/// and other scripts fall back by the interface language.
const FAMILIES: [&str; 2] = ["Segoe UI Variable Text", "Segoe UI"];

/// The family the text is set in when none is chosen: the first of
/// `FAMILIES` the system has.
pub(crate) fn default_family() -> &'static str {
    static FOUND: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    FOUND.get_or_init(|| {
        FAMILIES
            .into_iter()
            .find(|name| crate::system_fonts::family_usable(name) == Some(true))
            .unwrap_or(FAMILIES[0])
    })
}

/// A line of text alone in an image (`text_image`): premultiplied RGBA,
/// `width` × `height` pixels, the text starting at `origin` (its left end on
/// its baseline, on a whole row) and running `advance` pixels across.
pub(crate) struct TextImage {
    pub width: u32,
    pub height: u32,
    pub origin: [f32; 2],
    pub advance: f32,
    pub pixels: Vec<u8>,
}

thread_local! {
    /// The painters `text_image` sets text with, by family, for the
    /// interface language they were made in.
    static TEXT_PAINTERS: RefCell<Vec<Painter>> = const { RefCell::new(Vec::new()) };
}

/// `text` alone in an image, set as the interface sets its own (see the
/// module's comment): in `family` (the default when the system lacks it or
/// it cannot show the text), in a name's weight, `size` pixels high, in
/// `color`. For text drawn into an image that moves as one, such as a
/// curve's texture. None when DirectWrite fails.
pub(crate) fn text_image(text: &str, family: &str, size: f32, color: Rgb) -> Option<TextImage> {
    let locale = argus_core::i18n::locale().tag();
    let chosen = argus_core::monitors::font_family(family).unwrap_or_default();
    TEXT_PAINTERS.with_borrow_mut(|painters| {
        painters.retain(|painter| painter.locale_tag == locale);
        let index = match painters.iter().position(|painter| painter.chosen == chosen) {
            Some(index) => index,
            None => {
                if painters.len() >= 2 {
                    painters.remove(0);
                }
                painters.push(Painter::new(size.round() as i32, &chosen, 0)?);
                painters.len() - 1
            }
        };
        painters[index].text_image(text, size, color)
    })
}

/// Sets text with DirectWrite and composes the image: premultiplied BGRA,
/// `width` × `height`. The factory, the face, the text formats of each size
/// and the display's text rendering parameters stay for the next image.
pub(crate) struct Painter {
    factory: IDWriteFactory3,
    renderer: IDWriteTextRenderer,
    collection: IDWriteFontCollection1,
    family: HSTRING,
    locale: HSTRING,
    pub locale_tag: &'static str,
    /// The formats made so far, by size and weight (a value's or a name's).
    formats: RefCell<HashMap<(u32, bool), IDWriteTextFormat>>,
    /// Cached `Fonts::width` measurements keyed by `(size, value, text)` hash.
    widths: RefCell<HashMap<u64, (i32, bool, String, i32)>>,
    masks: RefCell<RunMasks>,
    typography: IDWriteTypography,
    /// The capitals' height per pixel of size.
    cap: f32,
    pub font_weight: u16,
    /// The display's alpha correction, as the interface applies it.
    gamma: [f32; 4],
    contrast: f32,
    /// The labels' size it was made for.
    pub font: i32,
    /// The family it was asked for (`TaskbarMonitor::font`), whether or not
    /// the text is set in it.
    pub chosen: String,
}

impl Painter {
    /// A painter for labels `font` pixels high, set in the family `chosen`
    /// when the system has it and it can show the readings, else in the
    /// default (`FAMILIES`).
    pub fn new(font: i32, chosen: &str, font_weight: u16) -> Option<Self> {
        unsafe {
            let factory: IDWriteFactory3 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let params: IDWriteRenderingParams1 =
                factory.CreateRenderingParams().ok()?.cast().ok()?;
            let chosen = argus_core::monitors::font_family(chosen);
            let read = |fresh: bool| {
                let mut collection = None;
                factory
                    .GetSystemFontCollection(false, &mut collection, fresh)
                    .ok()?;
                collection
            };
            let mut collection = read(false)?;
            // A chosen family not found may have been installed since the
            // collection was last read.
            if let Some(name) = chosen.as_deref()
                && crate::system_fonts::find_family(&collection, name).is_none()
            {
                collection = read(true).unwrap_or(collection);
            }
            let picked = chosen.as_deref().and_then(|name| {
                crate::system_fonts::find_family(&collection, name)
                    .filter(|(_, usable)| *usable)
                    .map(|(index, _)| (HSTRING::from(name), index))
            });
            let (family, index) = picked.or_else(|| {
                FAMILIES.iter().find_map(|name| {
                    let (mut index, mut exists) = (0, BOOL(0));
                    collection
                        .FindFamilyName(&HSTRING::from(*name), &mut index, &mut exists)
                        .ok()?;
                    exists.as_bool().then(|| (HSTRING::from(*name), index))
                })
            })?;
            let typography = factory.CreateTypography().ok()?;
            typography
                .AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                })
                .ok()?;
            let face = collection
                .GetFontFamily(index)
                .ok()?
                .GetFirstMatchingFont(
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                )
                .ok()?;
            let mut metrics = DWRITE_FONT_METRICS::default();
            face.GetMetrics(&mut metrics);
            let locale_tag = argus_core::i18n::locale().tag();
            Some(Self {
                renderer: Renderer.into(),
                collection,
                family,
                locale: HSTRING::from(locale_tag),
                locale_tag,
                formats: RefCell::new(HashMap::new()),
                widths: RefCell::new(HashMap::new()),
                masks: RefCell::default(),
                typography,
                cap: f32::from(metrics.capHeight) / f32::from(metrics.designUnitsPerEm.max(1)),
                font_weight,
                gamma: gpui_kit::gpui::get_gamma_correction_ratios(params.GetGamma()),
                contrast: params.GetGrayscaleEnhancedContrast(),
                factory,
                font,
                chosen: chosen.unwrap_or_default(),
            })
        }
    }

    /// The format for text `size` pixels high, in a value's weight or a
    /// name's.
    fn format(&self, size: f32, value: bool) -> Option<IDWriteTextFormat> {
        let size = size.max(1.);
        if let Some(format) = self.formats.borrow().get(&(size.to_bits(), value)) {
            return Some(format.clone());
        }
        let weight = match self.font_weight {
            0 if value => VALUE_WEIGHT,
            0 => NAME_WEIGHT,
            weight => f32::from(weight),
        };
        let format = unsafe {
            let format = self
                .factory
                .CreateTextFormat(
                    &self.family,
                    &self.collection,
                    DWRITE_FONT_WEIGHT(weight as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    &self.locale,
                )
                .ok()?;
            let _ = format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            // A variable face is set at exactly this weight, as the
            // interface sets it, not at its nearest named instance.
            if let Ok(format) = format.cast::<IDWriteTextFormat3>() {
                let _ = format.SetFontAxisValues(&[DWRITE_FONT_AXIS_VALUE {
                    axisTag: DWRITE_FONT_AXIS_TAG_WEIGHT,
                    value: weight,
                }]);
            }
            format
        };
        self.formats
            .borrow_mut()
            .insert((size.to_bits(), value), format.clone());
        Some(format)
    }

    /// `text` laid out on one line.
    fn text(&self, text: &str, size: f32, value: bool) -> Option<IDWriteTextLayout> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let format = self.format(size, value)?;
        unsafe {
            let layout = self
                .factory
                .CreateTextLayout(&wide, &format, f32::INFINITY, f32::INFINITY)
                .ok()?;
            let _ = layout.SetTypography(
                &self.typography,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: wide.len() as u32,
                },
            );
            Some(layout)
        }
    }

    fn rasterize(
        &self,
        layout: &IDWriteTextLayout,
        mask: &mut Mask,
        samples: &mut Vec<u8>,
        origin: [f32; 2],
    ) -> bool {
        let mut target = Target {
            painter: self,
            mask,
            samples,
            baseline: origin[1],
        };
        unsafe {
            layout
                .Draw(
                    Some((&raw mut target).cast::<std::ffi::c_void>().cast_const()),
                    &self.renderer,
                    origin[0],
                    origin[1],
                )
                .is_ok()
        }
    }

    /// `text` on one line in a name's weight, `size` pixels high, in
    /// `color`, alone in an image of its own (`text_image`).
    fn text_image(&self, text: &str, size: f32, color: Rgb) -> Option<TextImage> {
        let layout = self.text(text, size, false)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        let mut line = [DWRITE_LINE_METRICS::default()];
        let mut lines = 0;
        unsafe {
            layout.GetMetrics(&mut metrics).ok()?;
            layout.GetLineMetrics(Some(&mut line), &mut lines).ok()?;
        }
        // Room for what glyphs reach past the line's box and advance.
        let pad = (size / 3.).ceil() + 1.;
        let advance = metrics.widthIncludingTrailingWhitespace;
        let width = (advance + 2. * pad).ceil() as i32;
        let height = (metrics.height + 2. * pad).ceil() as i32;
        // On a whole row, as the interface places its glyphs.
        let origin = [pad, (pad + line[0].baseline).round()];
        let mut pixels = vec![[0f32; 4]; (width * height) as usize];
        let mut mask = Mask::default();
        self.rasterize(&layout, &mut mask, &mut Vec::new(), origin);
        mask.paint(self, &mut pixels, width, color, 1.);
        let byte = |v: f32| (v.clamp(0., 1.) * 255. + 0.5) as u8;
        Some(TextImage {
            width: width as u32,
            height: height as u32,
            origin,
            advance,
            pixels: pixels
                .iter()
                .flat_map(|&[r, g, b, a]| [byte(r), byte(g), byte(b), byte(a)])
                .collect(),
        })
    }

    /// The image of `layout` on a light or dark taskbar, with what the
    /// pointer is on lit up (`Layout::lit`). Every pixel keeps a trace of
    /// alpha so that the whole window answers the pointer, not only its
    /// glyphs.
    pub fn paint(
        &self,
        layout: &Layout,
        light: bool,
        lit: Option<&Glow>,
        scale: f32,
    ) -> Option<Vec<u8>> {
        let mut scratch = PaintScratch::default();
        let mut bytes = Vec::new();
        self.paint_into(layout, light, lit, scale, &mut scratch, &mut bytes)
            .then_some(bytes)
    }

    pub(crate) fn paint_into(
        &self,
        layout: &Layout,
        light: bool,
        lit: Option<&Glow>,
        scale: f32,
        scratch: &mut PaintScratch,
        bytes: &mut Vec<u8>,
    ) -> bool {
        let (width, height) = (layout.width, layout.height);
        if width <= 0 || height <= 0 {
            return false;
        }
        let colors = colors(effective_light(layout.background.as_ref(), light));
        let len = (width * height) as usize;
        scratch.pixels.clear();
        scratch.pixels.resize(len, [0f32; 4]);
        for tile in &layout.tiles {
            fill(
                &mut scratch.pixels,
                width,
                tile.rect.map(|v| v as f32),
                6. * scale,
                colors.ink,
                colors.tile,
            );
            sparkline(
                &mut scratch.pixels,
                width,
                tile.curve,
                &tile.history,
                colors.paint(tile.paint),
                colors.curve,
            );
        }
        for band in &layout.bands {
            // Behind the labels' text, so faint that every glyph stays
            // clearer than it.
            sparkline(
                &mut scratch.pixels,
                width,
                band.curve,
                &band.history,
                colors.paint(band.paint),
                (colors.curve.0 * BEHIND, colors.curve.1 * BEHIND),
            );
        }
        for pill in &layout.pills {
            let [left, top, right, bottom] = pill.rect.map(|v| v as f32);
            fill(
                &mut scratch.pixels,
                width,
                [left, top, right, bottom],
                (bottom - top) / 2.,
                colors.ink,
                colors.pill,
            );
            if let Some(([x, y], radius)) = pill.dot {
                fill(
                    &mut scratch.pixels,
                    width,
                    [x - radius, y - radius, x + radius, y + radius],
                    radius,
                    colors.paint(pill.paint),
                    1.,
                );
            }
        }
        // The mark counting the readings with no room: a capsule's fill on
        // a button's corners, its text a name's.
        if let Some(more) = &layout.more {
            fill(
                &mut scratch.pixels,
                width,
                more.rect.map(|v| v as f32),
                4. * scale,
                colors.ink,
                colors.pill,
            );
        }
        let mark = layout.more.as_ref().map(|more| &more.run);
        self.masks.borrow_mut().paint(
            self,
            layout.runs.iter().chain(mark),
            scratch,
            width,
            &colors,
        );
        // The monitor's opacity scales its premultiplied text and tiles in
        // step; the optional background card and hover fill underneath keep
        // their own strengths, and every pixel keeps a trace of alpha for
        // pointer hit-testing.
        let opacity = f32::from(layout.opacity.clamp(60, 100)) / 100.;
        if opacity < 1. {
            for pixel in &mut scratch.pixels {
                for channel in pixel {
                    *channel *= opacity;
                }
            }
        }
        if layout.background.is_some() || lit.is_some() {
            scratch.backdrop.clear();
            scratch.backdrop.resize(len, [0f32; 4]);
            if let Some(background) = &layout.background {
                fill_background_card(&mut scratch.backdrop, width, background, light, scale);
            }
            if let Some(lit) = lit {
                // The taskbar buttons' fill under the pointer, above the
                // background card and behind the monitor's content.
                let size = [width, height];
                fill_glow(
                    &mut scratch.backdrop,
                    lit,
                    size,
                    layout.vertical,
                    scale,
                    colors.hover,
                );
            }
            for (fg, bg) in scratch.pixels.iter_mut().zip(&scratch.backdrop) {
                let clear = 1. - fg[3];
                for channel in 0..4 {
                    fg[channel] += bg[channel] * clear;
                }
            }
        } else if scratch.backdrop.capacity() > 0 {
            scratch.backdrop = Vec::new();
        }
        bytes.resize(len * 4, 0);
        for (dst, &[r, g, b, a]) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(&scratch.pixels) {
            let byte = |v: f32| (v.clamp(0., 1.) * 255. + 0.5) as u8;
            *dst = if a == 0. {
                [0, 0, 0, 1]
            } else {
                [byte(b), byte(g), byte(r), byte(a).max(1)]
            };
        }
        true
    }
}

impl Fonts for Painter {
    fn width(&self, text: &str, size: i32, value: bool) -> i32 {
        if text.is_empty() {
            return 0;
        }
        let key = width_cache_key(size, value, text);
        if let Some(cached) = self.widths.borrow().get(&key).and_then(|entry| {
            (entry.0 == size && entry.1 == value && entry.2 == text).then_some(entry.3)
        }) {
            return cached;
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        let measured = self
            .text(text, size as f32, value)
            .and_then(|layout| unsafe { layout.GetMetrics(&mut metrics) }.ok())
            .map_or(0, |_| {
                metrics.widthIncludingTrailingWhitespace.ceil() as i32
            });
        let mut widths = self.widths.borrow_mut();
        if widths.len() >= MAX_PAINTER_WIDTHS {
            widths.clear();
        }
        widths.insert(key, (size, value, text.to_owned(), measured));
        measured
    }

    fn cap(&self, size: i32) -> f32 {
        self.cap * size as f32
    }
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

// The interface's alpha correction (`gpui_platform_windows` `direct_write.rs`,
// after `gpui_renderer_d3d11` `shaders.hlsl`): grey-scale coverage looks right only once
// corrected for the display's gamma and, for dark text, its contrast.

fn color_brightness([red, green, blue]: Rgb) -> f32 {
    red * 0.30 + green * 0.59 + blue * 0.11
}

fn light_on_dark_contrast(enhanced_contrast: f32, brightness: f32) -> f32 {
    enhanced_contrast * (4.0 * (0.75 - brightness)).clamp(0.0, 1.0)
}

fn enhance_contrast(alpha: f32, contrast: f32) -> f32 {
    alpha * (contrast + 1.0) / (alpha * contrast + 1.0)
}

fn apply_alpha_correction(alpha: f32, brightness: f32, gamma_ratios: [f32; 4]) -> f32 {
    let brightness_adjustment = gamma_ratios[0] * brightness + gamma_ratios[1];
    let correction =
        brightness_adjustment * alpha + (gamma_ratios[2] * brightness + gamma_ratios[3]);
    alpha + alpha * (1.0 - alpha) * correction
}

/// Where one run's glyphs go while DirectWrite hands them over.
struct Target<'a> {
    painter: &'a Painter,
    mask: &'a mut Mask,
    samples: &'a mut Vec<u8>,
    /// The row's baseline, pixels from the image's top.
    baseline: f32,
}

impl Target<'_> {
    /// Rasterizes a run of glyphs as the interface does on a translucent
    /// window: DirectWrite's grayscale coverage, corrected when painted.
    fn glyphs(&mut self, run: &DWRITE_GLYPH_RUN, x: f32) -> windows::core::Result<()> {
        let Some(face) = run.fontFace.as_ref() else {
            return Ok(());
        };
        let face: IDWriteFontFace3 = face.cast()?;
        let (mut mode, mut grid) = (
            DWRITE_RENDERING_MODE1::default(),
            DWRITE_GRID_FIT_MODE::default(),
        );
        unsafe {
            face.GetRecommendedRenderingMode(
                run.fontEmSize,
                96.,
                96.,
                None,
                false,
                DWRITE_OUTLINE_THRESHOLD_ANTIALIASED,
                DWRITE_MEASURING_MODE_NATURAL,
                None,
                &mut mode,
                &mut grid,
            )?;
        }
        // Glyph run analysis does not take outlines, which large sizes get.
        if mode == DWRITE_RENDERING_MODE1_OUTLINE {
            mode = DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC;
        }
        let analysis = unsafe {
            self.painter.factory.CreateGlyphRunAnalysis(
                run,
                None,
                mode,
                DWRITE_MEASURING_MODE_NATURAL,
                grid,
                DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                x,
                self.baseline,
            )?
        };
        let bounds = unsafe { analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)? };
        let (columns, rows) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
        if columns <= 0 || rows <= 0 {
            return Ok(());
        }
        self.samples.clear();
        self.samples.resize((columns * rows) as usize, 0);
        unsafe { analysis.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &bounds, self.samples)? };
        self.mask.record(bounds, self.samples);
        Ok(())
    }
}

/// Hands DirectWrite's glyph runs to the `Target` they are drawn for.
#[implement(IDWriteTextRenderer)]
struct Renderer;

#[allow(non_snake_case)]
impl IDWritePixelSnapping_Impl for Renderer_Impl {
    fn IsPixelSnappingDisabled(
        &self,
        _context: *const std::ffi::c_void,
    ) -> windows::core::Result<BOOL> {
        Ok(BOOL(0))
    }

    fn GetCurrentTransform(
        &self,
        _context: *const std::ffi::c_void,
        transform: *mut DWRITE_MATRIX,
    ) -> windows::core::Result<()> {
        unsafe {
            *transform = DWRITE_MATRIX {
                m11: 1.,
                m12: 0.,
                m21: 0.,
                m22: 1.,
                dx: 0.,
                dy: 0.,
            };
        }
        Ok(())
    }

    fn GetPixelsPerDip(&self, _context: *const std::ffi::c_void) -> windows::core::Result<f32> {
        Ok(1.)
    }
}

#[allow(non_snake_case)]
impl IDWriteTextRenderer_Impl for Renderer_Impl {
    fn DrawGlyphRun(
        &self,
        context: *const std::ffi::c_void,
        x: f32,
        _y: f32,
        _measuring: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _description: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _effect: Ref<IUnknown>,
    ) -> windows::core::Result<()> {
        if context.is_null() || run.is_null() {
            return Ok(());
        }
        let target = unsafe { &mut *(context.cast::<Target>().cast_mut()) };
        target.glyphs(unsafe { &*run }, x)
    }

    fn DrawUnderline(
        &self,
        _context: *const std::ffi::c_void,
        _x: f32,
        _y: f32,
        _underline: *const DWRITE_UNDERLINE,
        _effect: Ref<IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _context: *const std::ffi::c_void,
        _x: f32,
        _y: f32,
        _strikethrough: *const DWRITE_STRIKETHROUGH,
        _effect: Ref<IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        _context: *const std::ffi::c_void,
        _x: f32,
        _y: f32,
        _object: Ref<IDWriteInlineObject>,
        _sideways: BOOL,
        _right_to_left: BOOL,
        _effect: Ref<IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Cell, Fonts, Group, Look, Painter, Run, Tone, fill, fill_joined, lay_out};
    use crate::settings::TaskbarStyle as Style;
    use argus_view_logic::heat::Level;

    #[test]
    fn font_weight_applies_to_names_and_values() {
        let Some(default) = Painter::new(16, "", 0) else {
            return;
        };
        let weights = |painter: &Painter| {
            [false, true]
                .map(|value| unsafe { painter.format(16.0, value).unwrap().GetFontWeight().0 })
        };
        assert_eq!(weights(&default), [400, 500]);
        for weight in argus_core::monitors::TASKBAR_FONT_WEIGHTS
            .into_iter()
            .filter(|&weight| weight != 0)
        {
            let painter = Painter::new(16, "", weight).unwrap();
            assert_eq!(weights(&painter), [i32::from(weight); 2]);
        }
    }

    #[test]
    fn joined_parts_fill_as_one_shape_with_round_corners() {
        let white = [1., 1., 1.];
        let (width, height) = (48, 24);
        let image = |rects: &[[f32; 4]]| {
            let mut pixels = vec![[0f32; 4]; (width * height) as usize];
            fill_joined(&mut pixels, width, rects, 4., white, 1.);
            move |x: i32, y: i32| pixels[(y * width + x) as usize][3]
        };
        // One rectangle: as `fill` rounds it.
        let one = [4., 2., 30., 20.];
        let mut alone = vec![[0f32; 4]; (width * height) as usize];
        fill(&mut alone, width, one, 4., white, 1.);
        let joined = image(&[one]);
        for y in 0..height {
            for x in 0..width {
                let expected = alone[(y * width + x) as usize][3];
                assert!((joined(x, y) - expected).abs() < 1e-5, "{x} {y}");
            }
        }
        // An L: a column whole, the top row on into the next column, the
        // gap between them filled.
        let l = image(&[[4., 2., 20., 22.], [20., 2., 24., 12.], [24., 2., 40., 12.]]);
        // Straight edges are whole pixels in or out; the gap is filled.
        assert_eq!((l(10, 12), l(21, 6), l(30, 6)), (1., 1., 1.));
        assert_eq!((l(30, 12), l(41, 6), l(10, 22)), (0., 0., 0.));
        // Outer corners round: the shape's own and the end of the top row.
        assert_eq!((l(4, 2), l(39, 2), l(39, 11), l(4, 21)), (0., 0., 0., 0.));
        assert!(l(6, 4) > 0.5 && l(37, 9) > 0.5);
        // No corner where the parts meet along the top.
        assert_eq!((l(20, 2), l(24, 2)), (1., 1.));
        // The inner corner, under the top row beside the column, curves
        // into the space below it.
        assert_eq!(l(20, 12), 1.);
        assert!(l(21, 12) > 0.5 && l(20, 13) > 0.5);
        assert_eq!(l(23, 15), 0.);
    }

    fn look(style: Style) -> Look {
        Look {
            style,
            ..Look::default()
        }
    }

    fn rates(down: &str, up: &str) -> Group {
        let rate = |label: &str, value: &str| Cell {
            label: label.into(),
            value: value.into(),
            widest: "999.9 MB/s".into(),
            ..Cell::default()
        };
        Group {
            cells: vec![rate("↓", down), rate("↑", up)],
            tone: Tone::Network,
            history: vec![0.1, 0.3],
            pair: Vec::new(),
        }
    }

    #[test]
    fn cached_glyphs_match_fresh_text_after_layout_and_theme_changes() {
        let Some(painter) = Painter::new(16, "", 0) else {
            return;
        };
        let mut layout = lay_out(
            &[rates("11 MB/s", "0 B/s")],
            60,
            1.25,
            look(Style::Curves),
            &painter,
            None,
        );
        assert!(layout.runs.len() >= 2);
        layout.runs[0].text = "文 A ↓".into();
        for (index, light) in [false, true, true, false].into_iter().enumerate() {
            if index == 2 {
                layout.runs[1].text = "4.7".into();
                layout.runs[0].x = -2;
            }
            if index == 3 {
                layout.runs[0].baseline += 1;
                layout.runs[1].size += 1;
                layout.runs[1].value = !layout.runs[1].value;
            }
            let fresh = Painter::new(16, "", painter.font_weight)
                .unwrap()
                .paint(&layout, light, None, 1.25);
            assert!(painter.paint(&layout, light, None, 1.25) == fresh);
            assert!(painter.paint(&layout, light, None, 1.25) == fresh);
        }
    }

    /// The chosen family sets the text (Consolas: narrow and wide letters of
    /// one advance); one the system lacks, or a symbol font, gives way to the
    /// default.
    #[test]
    fn text_is_set_in_the_chosen_family_or_else_the_default() {
        let Some(usual) = Painter::new(16, "", 0) else {
            return;
        };
        let widths =
            |painter: &Painter| ["iiii", "MMMM"].map(|text| painter.width(text, 16, false));
        let [narrow, wide] = widths(&usual);
        assert!(narrow < wide, "{narrow} {wide}");
        let mono = Painter::new(16, " Consolas ", 0).unwrap();
        assert_eq!(mono.chosen, "Consolas");
        let [narrow, wide] = widths(&mono);
        assert_eq!(narrow, wide);
        for missing in ["Contoso Sans", "Wingdings"] {
            let painter = Painter::new(16, missing, 0).unwrap();
            assert_eq!(painter.chosen, missing);
            assert_eq!(widths(&painter), widths(&usual), "{missing}");
        }
    }

    #[test]
    fn text_shows_in_its_runs_and_the_rest_keeps_a_trace_of_alpha() {
        let Some(painter) = Painter::new(16, "", 0) else {
            return;
        };
        let groups = vec![Group {
            cells: vec![Cell {
                label: "CPU".into(),
                value: "88%".into(),
                widest: "100%".into(),
                level: Level::High,
                ..Cell::default()
            }],
            ..Group::default()
        }];
        let layout = lay_out(&groups, 48, 1.25, look(Style::Labels), &painter, None);
        let pixels = painter.paint(&layout, false, None, 1.25).unwrap();
        assert_eq!(pixels.len(), (layout.width * layout.height * 4) as usize);
        let at = |x: i32, y: i32| {
            let index = ((y * layout.width + x) * 4) as usize;
            [
                pixels[index],
                pixels[index + 1],
                pixels[index + 2],
                pixels[index + 3],
            ]
        };
        // The corner holds no text, only the trace.
        assert_eq!(at(0, 0), [0, 0, 0, 1]);
        // The high value is amber on a dark taskbar (premultiplied, red the
        // strongest channel); the name is white.
        let strongest = |run: &Run| {
            let right = run.x + painter.width(&run.text, run.size, run.value);
            (run.baseline - run.size..run.baseline + 3)
                .flat_map(|y| (run.x..right).map(move |x| (x, y)))
                .map(|(x, y)| at(x, y))
                .max_by_key(|pixel| pixel[3])
                .unwrap()
        };
        let value = strongest(&layout.runs[1]);
        assert!(value[3] > 200 && value[2] > value[0], "{value:?}");
        let name = strongest(&layout.runs[0]);
        assert!(name[3] > 120 && name[0] == name[2], "{name:?}");
        // Lower opacity dims premultiplied content while keeping both the
        // 1/255 hit-test floor and the taskbar's native hover fill intact:
        // the fill lights up the reading's line, and nothing else.
        let dim = lay_out(
            &groups,
            48,
            1.25,
            Look {
                opacity: 60,
                ..look(Style::Labels)
            },
            &painter,
            None,
        );
        let faded = painter.paint(&dim, false, None, 1.25).unwrap();
        let faded_at = |x: i32, y: i32| {
            let index = ((y * dim.width + x) * 4) as usize;
            [
                faded[index],
                faded[index + 1],
                faded[index + 2],
                faded[index + 3],
            ]
        };
        let bright = {
            let right = dim.runs[1].x + painter.width(&dim.runs[1].text, dim.runs[1].size, true);
            (dim.runs[1].baseline - dim.runs[1].size..dim.runs[1].baseline + 3)
                .flat_map(|y| (dim.runs[1].x..right).map(move |x| (x, y)))
                .map(|(x, y)| faded_at(x, y))
                .max_by_key(|pixel| pixel[3])
                .unwrap()
        };
        assert!(bright[3] > 60 && bright[3] < value[3], "{bright:?}");
        assert_eq!(faded_at(0, 0), [0, 0, 0, 1]);
        let target = &layout.lit[0].target;
        let (lit, lit_dim) = (layout.lit(target).unwrap(), dim.lit(target).unwrap());
        assert_eq!(lit, lit_dim);
        let hover_opaque = painter.paint(&layout, false, Some(&lit), 1.25).unwrap();
        let hover_dim = painter.paint(&dim, false, Some(&lit_dim), 1.25).unwrap();
        // Before the text, halfway down the line.
        let [left, top, _, bottom] = lit.bounds();
        let sample = (((top + bottom) / 2 * layout.width + left + 1) * 4) as usize;
        assert_eq!(
            &hover_opaque[sample..sample + 4],
            &hover_dim[sample..sample + 4]
        );
        assert!(hover_opaque[sample + 3] > 1);
        assert_eq!(hover_opaque[..4], [0, 0, 0, 1]);
    }

    /// Readings as the taskbar shows them, for looking at the text and the
    /// styles (`ARGUS_TASKBAR_SAMPLES=<png path> cargo test -p argus --lib
    /// taskbar_samples -- --ignored`): each style on a dark and a light
    /// taskbar at 100 %, Windows 11's 48 px high and then Windows 10's
    /// 40 px, and beside it the same four times as large.
    #[test]
    #[ignore]
    fn taskbar_samples() {
        let Ok(path) = std::env::var("ARGUS_TASKBAR_SAMPLES") else {
            return;
        };
        let wave = |level: f32, swing: f32, seed: f32| {
            (0..40)
                .map(|i| {
                    let t = i as f32;
                    (level + swing * (0.6 * (t * 0.31 + seed).sin() + 0.3 * (t * 0.77).sin()))
                        .clamp(0.02, 0.98)
                })
                .collect::<Vec<_>>()
        };
        let reading = |label: &str, value: &str, widest: &str, high: bool, tone, history| Group {
            cells: vec![Cell {
                label: label.into(),
                value: value.into(),
                widest: widest.into(),
                level: if high { Level::High } else { Level::Normal },
                ..Cell::default()
            }],
            tone,
            history,
            pair: Vec::new(),
        };
        let mut network = rates("12.4 MB/s", "860 KB/s");
        network.history = wave(0.35, 0.3, 4.4);
        network.pair = vec![wave(0.3, 0.25, 5.1), wave(0.6, 0.3, 6.2)];
        let groups = vec![
            reading(
                "CPU",
                "41%",
                "100%",
                false,
                Tone::Cpu,
                wave(0.38, 0.22, 0.4),
            ),
            reading(
                "内存",
                "72%",
                "100%",
                false,
                Tone::Memory,
                wave(0.7, 0.04, 1.3),
            ),
            reading("GPU", "88%", "100%", true, Tone::Gpu, wave(0.74, 0.2, 2.2)),
            reading(
                "CPU",
                "63 °C",
                "100 °C",
                false,
                Tone::Cpu,
                wave(0.6, 0.08, 3.1),
            ),
            network,
        ];
        let painter = Painter::new(15, "", 0).unwrap();
        let mut strips = Vec::new();
        for (height, style) in [48, 40].into_iter().flat_map(|height| {
            [
                Style::Labels,
                Style::Graphs,
                Style::Curves,
                Style::Capsules,
                Style::Figures,
            ]
            .map(|style| (height, style))
        }) {
            let layout = lay_out(&groups, height, 1., look(style), &painter, None);
            for (light, background) in [(false, [28u8, 28, 30]), (true, [238, 238, 240])] {
                let image = painter.paint(&layout, light, None, 1.).unwrap();
                strips.push((layout.width, layout.height, image, background));
            }
        }
        let width = strips.iter().map(|strip| strip.0).max().unwrap() as u32;
        let height = strips.iter().map(|strip| strip.1).sum::<i32>() as u32;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for (strip_width, strip_height, image, background) in &strips {
            for y in 0..*strip_height {
                for x in 0..width as i32 {
                    let [b, g, r, a] = if x < *strip_width {
                        let at = ((y * strip_width + x) * 4) as usize;
                        [image[at], image[at + 1], image[at + 2], image[at + 3]]
                    } else {
                        [0, 0, 0, 0]
                    };
                    let over = |source: u8, under: u8| {
                        (u32::from(source) + u32::from(under) * (255 - u32::from(a)) / 255).min(255)
                            as u8
                    };
                    rgba.extend([
                        over(r, background[0]),
                        over(g, background[1]),
                        over(b, background[2]),
                        255,
                    ]);
                }
            }
        }
        let zoom = 4usize;
        let mut large = Vec::with_capacity(rgba.len() * zoom * zoom);
        for y in 0..(height as usize * zoom) {
            for x in 0..(width as usize * zoom) {
                let at = ((y / zoom) * width as usize + x / zoom) * 4;
                large.extend_from_slice(&rgba[at..at + 4]);
            }
        }
        let save = |pixels: Vec<u8>, width: u32, height: u32, path: &str| {
            tiny_skia::Pixmap::from_vec(
                pixels,
                tiny_skia::IntSize::from_wh(width, height).unwrap(),
            )
            .unwrap()
            .save_png(path)
            .unwrap();
        };
        save(rgba, width, height, &path);
        save(
            large,
            width * zoom as u32,
            height * zoom as u32,
            &path.replace(".png", "-4x.png"),
        );
    }

    #[test]
    #[ignore]
    fn taskbar_background_samples() {
        let Ok(path) = std::env::var("ARGUS_TASKBAR_BG_SAMPLES") else {
            return;
        };
        let wave = |level: f32, swing: f32, seed: f32| {
            (0..40)
                .map(|i| {
                    let t = i as f32;
                    (level + swing * (0.6 * (t * 0.31 + seed).sin() + 0.3 * (t * 0.77).sin()))
                        .clamp(0.02, 0.98)
                })
                .collect::<Vec<_>>()
        };
        let reading = |label: &str, value: &str, widest: &str, tone, history| Group {
            cells: vec![Cell {
                label: label.into(),
                value: value.into(),
                widest: widest.into(),
                ..Cell::default()
            }],
            tone,
            history,
            pair: Vec::new(),
        };
        let groups = vec![
            reading("CPU", "41%", "100%", Tone::Cpu, wave(0.38, 0.22, 0.4)),
            reading("MEM", "72%", "100%", Tone::Memory, wave(0.7, 0.04, 1.3)),
            reading("GPU", "63%", "100%", Tone::Gpu, wave(0.55, 0.16, 2.2)),
        ];
        let Some(painter) = Painter::new(15, "", 0) else {
            return;
        };
        let modes = [
            (
                "off",
                false,
                argus_core::monitors::TaskbarBackgroundColorMode::Theme,
                80,
                false,
            ),
            (
                "theme-dark-80",
                true,
                argus_core::monitors::TaskbarBackgroundColorMode::Theme,
                80,
                false,
            ),
            (
                "custom-dark-85",
                true,
                argus_core::monitors::TaskbarBackgroundColorMode::Dark,
                85,
                false,
            ),
            (
                "theme-light-80",
                true,
                argus_core::monitors::TaskbarBackgroundColorMode::Theme,
                80,
                true,
            ),
        ];
        let mut strips = Vec::new();
        for (height, style) in [
            (48, Style::Labels),
            (48, Style::Curves),
            (48, Style::Capsules),
            (48, Style::Figures),
            (32, Style::Labels),
        ] {
            for &(_, enabled, mode, opacity, light) in &modes {
                let layout = lay_out(
                    &groups,
                    height,
                    1.,
                    Look {
                        style,
                        background_enabled: enabled,
                        background_color_mode: mode,
                        background_opacity: opacity,
                        ..look(style)
                    },
                    &painter,
                    None,
                );
                let image = painter.paint(&layout, light, None, 1.).unwrap();
                strips.push((layout.width, layout.height, image, light));
            }
        }
        let width = strips.iter().map(|s| s.0).max().unwrap() as u32 + 24;
        let height = strips.iter().map(|s| s.1 + 8).sum::<i32>() as u32 + 8;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        let pad_row = |rgba: &mut Vec<u8>, y_abs: i32| {
            for x in 0..width as i32 {
                // Simulated bright gradient wallpaper to show readability.
                let t = x as f32 / width.max(1) as f32;
                let s = y_abs as f32 / height.max(1) as f32;
                let r = (195. + 45. * t).round() as u8;
                let g = (205. - 30. * s + 25. * t).round() as u8;
                let b = (225. - 20. * t + 15. * s).round() as u8;
                rgba.extend([r, g, b, 255]);
            }
        };
        let mut y_cursor = 0i32;
        for _ in 0..8 {
            pad_row(&mut rgba, y_cursor);
            y_cursor += 1;
        }
        for (sw, sh, image, _) in &strips {
            for y in 0..*sh {
                for x in 0..width as i32 {
                    let t = x as f32 / width.max(1) as f32;
                    let s = y_cursor as f32 / height.max(1) as f32;
                    let wr = (195. + 45. * t).round() as u8;
                    let wg = (205. - 30. * s + 25. * t).round() as u8;
                    let wb = (225. - 20. * t + 15. * s).round() as u8;
                    let lx = x - 12;
                    if lx >= 0 && lx < *sw {
                        let at = ((y * sw + lx) * 4) as usize;
                        let [b, g, r, a] = [image[at], image[at + 1], image[at + 2], image[at + 3]];
                        let over = |src: u8, dst: u8| {
                            (u32::from(src) + u32::from(dst) * (255 - u32::from(a)) / 255).min(255)
                                as u8
                        };
                        rgba.extend([over(r, wr), over(g, wg), over(b, wb), 255]);
                    } else {
                        rgba.extend([wr, wg, wb, 255]);
                    }
                }
                y_cursor += 1;
            }
            for _ in 0..8 {
                pad_row(&mut rgba, y_cursor);
                y_cursor += 1;
            }
        }
        tiny_skia::Pixmap::from_vec(rgba, tiny_skia::IntSize::from_wh(width, height).unwrap())
            .unwrap()
            .save_png(&path)
            .unwrap();
    }

    #[test]
    fn background_card_opacity_is_independent_of_foreground_opacity() {
        let Some(painter) = Painter::new(15, "", 0) else {
            return;
        };
        let groups = vec![Group {
            cells: vec![Cell {
                label: "CPU".into(),
                value: "41%".into(),
                widest: "100%".into(),
                ..Cell::default()
            }],
            tone: Tone::Cpu,
            ..Group::default()
        }];
        let opaque_fg = lay_out(
            &groups,
            48,
            1.,
            Look {
                opacity: 100,
                background_enabled: true,
                background_color_mode: argus_core::monitors::TaskbarBackgroundColorMode::Dark,
                background_opacity: 80,
                ..look(Style::Labels)
            },
            &painter,
            None,
        );
        let dim_fg = lay_out(
            &groups,
            48,
            1.,
            Look {
                opacity: 60,
                background_enabled: true,
                background_color_mode: argus_core::monitors::TaskbarBackgroundColorMode::Dark,
                background_opacity: 80,
                ..look(Style::Labels)
            },
            &painter,
            None,
        );
        let img_opaque = painter.paint(&opaque_fg, false, None, 1.).unwrap();
        let img_dim = painter.paint(&dim_fg, false, None, 1.).unwrap();
        let bg = opaque_fg.background.expect("background enabled");
        // Sample inside the card away from glyphs (top-left interior).
        let sample_x = bg.rect[0] + 6;
        let sample_y = bg.rect[1] + 2;
        let idx = ((sample_y * opaque_fg.width + sample_x) * 4) as usize;
        assert_eq!(&img_opaque[idx..idx + 4], &img_dim[idx..idx + 4]);
        // 80% opacity -> alpha around 204 (accounting for subtle border blend).
        assert!(img_opaque[idx + 3] >= 195 && img_opaque[idx + 3] <= 220);
        // Outside the card stays on the 1/255 hit-test floor.
        assert_eq!(&img_opaque[0..4], &[0, 0, 0, 1]);
    }

    #[test]
    fn background_card_adapts_automatic_foreground_contrast() {
        let Some(painter) = Painter::new(15, "", 0) else {
            return;
        };
        let groups = vec![Group {
            cells: vec![Cell {
                label: "CPU".into(),
                value: "41%".into(),
                widest: "100%".into(),
                ..Cell::default()
            }],
            tone: Tone::Plain,
            ..Group::default()
        }];
        let darkest_in_run = |pixels: &[u8], width: i32, run: &Run| {
            let right = run.x + painter.width(&run.text, run.size, run.value);
            (run.baseline - run.size..run.baseline + 3)
                .flat_map(|y| (run.x..right).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let i = ((y * width + x) * 4) as usize;
                    let [b, g, r, a] = [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]];
                    if a == 0 {
                        255u32
                    } else {
                        ((u32::from(r) * 30 + u32::from(g) * 59 + u32::from(b) * 11) * 255)
                            / (u32::from(a) * 100)
                    }
                })
                .min()
                .unwrap_or(255)
        };
        let brightest_in_run = |pixels: &[u8], width: i32, run: &Run| {
            let right = run.x + painter.width(&run.text, run.size, run.value);
            (run.baseline - run.size..run.baseline + 3)
                .flat_map(|y| (run.x..right).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let i = ((y * width + x) * 4) as usize;
                    let [b, g, r, a] = [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]];
                    if a == 0 {
                        0u32
                    } else {
                        ((u32::from(r) * 30 + u32::from(g) * 59 + u32::from(b) * 11) * 255)
                            / (u32::from(a) * 100)
                    }
                })
                .max()
                .unwrap_or(0)
        };

        // Dark taskbar + opaque Light card => dark automatic text.
        let light_card = lay_out(
            &groups,
            48,
            1.,
            Look {
                label_color_mode: argus_core::monitors::ColorMode::Monochrome,
                value_color_mode: argus_core::monitors::ColorMode::Monochrome,
                background_enabled: true,
                background_color_mode: argus_core::monitors::TaskbarBackgroundColorMode::Light,
                background_opacity: 100,
                ..look(Style::Labels)
            },
            &painter,
            None,
        );
        let light_img = painter.paint(&light_card, false, None, 1.).unwrap();
        assert!(darkest_in_run(&light_img, light_card.width, &light_card.runs[1]) < 80);

        // Light taskbar + opaque Dark card => bright automatic text.
        let dark_card = lay_out(
            &groups,
            48,
            1.,
            Look {
                label_color_mode: argus_core::monitors::ColorMode::Monochrome,
                value_color_mode: argus_core::monitors::ColorMode::Monochrome,
                background_enabled: true,
                background_color_mode: argus_core::monitors::TaskbarBackgroundColorMode::Dark,
                background_opacity: 100,
                ..look(Style::Labels)
            },
            &painter,
            None,
        );
        let dark_img = painter.paint(&dark_card, true, None, 1.).unwrap();
        assert!(brightest_in_run(&dark_img, dark_card.width, &dark_card.runs[1]) > 180);

        // Zero-opacity card keeps the taskbar theme's foreground palette.
        let clear_card = lay_out(
            &groups,
            48,
            1.,
            Look {
                label_color_mode: argus_core::monitors::ColorMode::Monochrome,
                value_color_mode: argus_core::monitors::ColorMode::Monochrome,
                background_enabled: true,
                background_color_mode: argus_core::monitors::TaskbarBackgroundColorMode::Light,
                background_opacity: 0,
                ..look(Style::Labels)
            },
            &painter,
            None,
        );
        let clear_img = painter.paint(&clear_card, false, None, 1.).unwrap();
        assert!(brightest_in_run(&clear_img, clear_card.width, &clear_card.runs[1]) > 200);

        // Low-opacity opposite-theme cards follow the composited surface
        // luminance rather than flipping text against a faint tint.
        let faint_dark_card = lay_out(
            &groups,
            48,
            1.,
            Look {
                label_color_mode: argus_core::monitors::ColorMode::Monochrome,
                value_color_mode: argus_core::monitors::ColorMode::Monochrome,
                background_enabled: true,
                background_color_mode: argus_core::monitors::TaskbarBackgroundColorMode::Dark,
                background_opacity: 15,
                ..look(Style::Labels)
            },
            &painter,
            None,
        );
        let faint_dark_img = painter.paint(&faint_dark_card, true, None, 1.).unwrap();
        assert!(
            darkest_in_run(
                &faint_dark_img,
                faint_dark_card.width,
                &faint_dark_card.runs[1]
            ) < 80
        );

        let faint_light_card = lay_out(
            &groups,
            48,
            1.,
            Look {
                label_color_mode: argus_core::monitors::ColorMode::Monochrome,
                value_color_mode: argus_core::monitors::ColorMode::Monochrome,
                background_enabled: true,
                background_color_mode: argus_core::monitors::TaskbarBackgroundColorMode::Light,
                background_opacity: 15,
                ..look(Style::Labels)
            },
            &painter,
            None,
        );
        let faint_light_img = painter.paint(&faint_light_card, false, None, 1.).unwrap();
        assert!(
            brightest_in_run(
                &faint_light_img,
                faint_light_card.width,
                &faint_light_card.runs[1]
            ) > 180
        );
    }
}
