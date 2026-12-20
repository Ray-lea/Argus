//! Chart raster textures, cached surfaces, and sprite caches (dots and sparklines).
use super::geometry;
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) const MAX_DIMENSION: u32 = 16_384;
pub(super) const MAX_BUILD_BYTES: usize = 128 << 20;
pub(super) const MAX_IN_FLIGHT_BYTES: usize = 192 << 20;

#[derive(Default)]
pub(super) struct RasterBudget {
    pub(super) used: AtomicUsize,
    pub(super) peak: AtomicUsize,
}

pub(super) static IN_FLIGHT: RasterBudget = RasterBudget {
    used: AtomicUsize::new(0),
    peak: AtomicUsize::new(0),
};

pub(super) fn peak_in_flight() -> usize {
    IN_FLIGHT.peak.load(Ordering::Relaxed)
}

pub(super) fn reserved_bytes() -> usize {
    IN_FLIGHT.used.load(Ordering::Relaxed)
}

pub(super) struct Reservation<'a> {
    used: &'a AtomicUsize,
    bytes: usize,
}

impl<'a> Reservation<'a> {
    pub(super) fn try_new(budget: &'a RasterBudget, bytes: usize, limit: usize) -> Option<Self> {
        let used = &budget.used;
        let before = used
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                current.checked_add(bytes).filter(|total| *total <= limit)
            })
            .ok()?;
        budget.peak.fetch_max(before + bytes, Ordering::Relaxed);
        Some(Self { used, bytes })
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.used.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

pub(super) struct Texture {
    pub(super) image: Arc<RenderImage>,
    pub(super) series: Arc<Vec<Series>>,
    #[cfg(target_os = "windows")]
    pub(super) has_fill: bool,
    pub(super) offset: Point<Pixels>,
    pub(super) size: Size<Pixels>,
    pub(super) plot_size: Size<Pixels>,
    pub(super) geometry_start: f64,
    pub(super) span: f64,
    pub(super) min: f64,
    pub(super) max: f64,
    /// Where the top of the range was drawn, below the plot's top edge.
    pub(super) top: f32,
    /// The curve shape this texture was drawn with: the readout reads the
    /// same data the texture shows and interpolates it the same way.
    pub(super) smooth: bool,
    pub(super) content: u64,
}

#[derive(Default)]
pub(in crate::frontend) struct Surface {
    // A completed empty paint has an owner and no image. A pending paint has neither.
    pub(super) owner: Option<EntityId>,
    pub(super) image: Option<ImageSurface>,
}

impl Surface {
    pub(super) fn diagnostics(&self, plot: &TimePlot, bounds: Bounds<Pixels>, end: f64) -> Value {
        let Some(image) = &self.image else {
            return serde_json::json!({"state":if self.owner.is_some() {"empty"} else {"pending"}});
        };
        let at = image.bounds_at(plot, bounds, end);
        let state = match &image.handle {
            Some(handle) if handle.is_clipped_out() => "clipped",
            Some(_) => "painted",
            None => "unpainted",
        };
        serde_json::json!({"state":state,"bounds":[f32::from(at.left()),f32::from(at.top()),f32::from(at.size.width),f32::from(at.size.height)]})
    }

    pub(super) fn translate(
        &self,
        plot: &TimePlot,
        bounds: Bounds<Pixels>,
        end: f64,
        window: &mut Window,
    ) -> bool {
        self.owner.is_some()
            && self
                .image
                .as_ref()
                .is_none_or(|image| image.translate(plot, bounds, end, window))
    }
}

pub(in crate::frontend) struct ImageSurface {
    pub(super) handle: Option<PaintedPrimitive>,
    pub(super) _image: Arc<RenderImage>,
    pub(super) offset: Point<Pixels>,
    pub(super) size: Size<Pixels>,
    pub(super) plot_size: Size<Pixels>,
    pub(super) geometry_start: f64,
    pub(super) span: f64,
    pub(super) min: f64,
    pub(super) max: f64,
    pub(super) top: f32,
    /// The series this texture shows, and the curve shape it was drawn with:
    /// the readout reads them so its dot sits on the drawn curve even while a
    /// newer revision is still rasterizing.
    pub(super) series: Arc<Vec<Series>>,
    pub(super) smooth: bool,
}

impl ImageSurface {
    /// The height on screen at which the curve this texture holds passes
    /// through `value`: laid out as the raster laid it out, then moved and
    /// stretched as `bounds_at` places the texture (a rescale easing in).
    pub(super) fn curve_y(&self, plot: &TimePlot, bounds: Bounds<Pixels>, value: f64) -> Pixels {
        let k = plot.rescale_factor(self.max, Instant::now());
        let sy = f32::from(bounds.size.height) / f32::from(self.plot_size.height) * k;
        let height = f64::from(f32::from(self.plot_size.height));
        let drawn = height
            - (value - self.min) / (self.max - self.min).max(f64::EPSILON)
                * (height - f64::from(self.top));
        bounds.top() + bounds.size.height * (1. - k) + px(drawn as f32 * sy)
    }

    pub(super) fn bounds_at(
        &self,
        plot: &TimePlot,
        bounds: Bounds<Pixels>,
        end: f64,
    ) -> Bounds<Pixels> {
        let span = (plot.end - plot.start).max(1.);
        let sx = f32::from(bounds.size.width) / f32::from(self.plot_size.width)
            * (self.span / span) as f32;
        // A rescale easing in stretches the texture about the baseline.
        let k = plot.rescale_factor(self.max, Instant::now());
        let sy = f32::from(bounds.size.height) / f32::from(self.plot_size.height) * k;
        let origin = bounds.origin
            + point(self.offset.x * sx, self.offset.y * sy)
            + point(px(0.), bounds.size.height * (1. - k))
            + point(
                px(((self.geometry_start - (end - span)) / span) as f32
                    * f32::from(bounds.size.width)),
                px(0.),
            );
        Bounds::new(origin, size(self.size.width * sx, self.size.height * sy))
    }

    pub(super) fn translate(
        &self,
        plot: &TimePlot,
        bounds: Bounds<Pixels>,
        end: f64,
        window: &mut Window,
    ) -> bool {
        self.handle.as_ref().is_some_and(|handle| {
            window.update_painted_bounds(handle, self.bounds_at(plot, bounds, end))
        })
    }
}

/// The hover readout's dot: 9 px across, the series colour inside a 2 px ring
/// of the tooltip's colour, as the interface's `.chart-dot`.
const DOT: f32 = 9.;
const DOT_RING: f32 = 2.;

/// Paint the readout dot at the curve's texture density. Track its height
/// in eighths of a device pixel, the same precision used for chart strips.
/// Nearly level traces otherwise change the overlay on every refresh even
/// when their height has changed by less than a hundredth of a pixel.
pub(super) fn paint_dot(window: &mut Window, center: Point<Pixels>, fill: Hsla, ring: Hsla) {
    let density = geometry::density(window);
    let Some(image) = dot_image(fill, ring, density, window) else {
        return;
    };
    let side = px(image.size(0).width.0 as f32 / density);
    let phases = 8. * window.scale_factor();
    let center = point(
        center.x,
        px((f32::from(center.y) * phases).round() / phases),
    );
    let bounds = Bounds::new(center - point(side / 2., side / 2.), size(side, side));
    if let Err(error) = window.paint_image_subpixel_static(bounds, image, 0) {
        argus_core::diagnostics::warn(
            "chart dot paint",
            argus_core::diagnostics::error_chain(error.as_ref()),
        );
    }
}

const MAX_DOTS: usize = 64;

thread_local! {
    static DOTS: RefCell<std::collections::VecDeque<(u64, Arc<RenderImage>)>> =
        const { RefCell::new(std::collections::VecDeque::new()) };
}

/// A dot's image, drawn once per colour pair and density: with a clear margin
/// of a pixel, so that area sampling at any offset never cuts its edge.
fn dot_image(
    fill: Hsla,
    ring: Hsla,
    density: f32,
    window: &mut Window,
) -> Option<Arc<RenderImage>> {
    let (fill, ring): (Rgba, Rgba) = (fill.into(), ring.into());
    let key = super::hash_of(
        [
            fill.r, fill.g, fill.b, fill.a, ring.r, ring.g, ring.b, ring.a, density,
        ]
        .map(f32::to_bits),
    );
    let cached = DOTS.with_borrow_mut(|dots| {
        let index = dots.iter().position(|(k, _)| *k == key)?;
        let entry = dots.remove(index)?;
        let image = entry.1.clone();
        dots.push_back(entry);
        Some(image)
    });
    if cached.is_some() {
        return cached;
    }
    let side = ((DOT + 2.) * density).ceil() as u32;
    let mut pixmap = tiny_skia::Pixmap::new(side, side)?;
    let middle = side as f32 / 2.;
    let outer = DOT / 2. * density;
    let inner = (DOT / 2. - DOT_RING) * density;
    let paint = |color: Rgba| -> Option<tiny_skia::Paint<'static>> {
        Some(tiny_skia::Paint {
            shader: tiny_skia::Shader::SolidColor(tiny_skia::Color::from_rgba(
                color.r, color.g, color.b, color.a,
            )?),
            anti_alias: true,
            ..Default::default()
        })
    };
    let disc = tiny_skia::PathBuilder::from_circle(middle, middle, outer)?;
    // The fill runs under the ring, which is drawn over it, as a CSS border
    // over its box's background.
    let ring_path = {
        let mut path = tiny_skia::PathBuilder::new();
        path.push_circle(middle, middle, outer);
        path.push_circle(middle, middle, inner);
        path.finish()?
    };
    for (path, color, rule) in [
        (&disc, fill, tiny_skia::FillRule::Winding),
        (&ring_path, ring, tiny_skia::FillRule::EvenOdd),
    ] {
        pixmap.fill_path(
            path,
            &paint(color)?,
            rule,
            tiny_skia::Transform::identity(),
            None,
        );
    }
    let mut pixels = pixmap.take();
    straight_bgra(&mut pixels);
    let buffer = image::RgbaImage::from_raw(side, side, pixels)?;
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
    let evicted = DOTS.with_borrow_mut(|dots| {
        dots.push_back((key, image.clone()));
        let excess = dots.len().saturating_sub(MAX_DOTS);
        dots.drain(..excess)
            .map(|(_, image)| image)
            .collect::<Vec<_>>()
    });
    for old in evicted {
        let _ = window.drop_image(old);
    }
    Some(image)
}

/// Trend images kept for reuse, the most recently painted last; the oldest
/// leave the atlas as new ones come.
const SPARKLINES: usize = 256;

thread_local! {
    static SPARKS: RefCell<std::collections::VecDeque<(u64, Arc<RenderImage>)>> =
        const { RefCell::new(std::collections::VecDeque::new()) };
    static TOPOLOGY_SPARKS: RefCell<std::collections::VecDeque<(u64, Arc<RenderImage>)>> =
        const { RefCell::new(std::collections::VecDeque::new()) };
}

pub(super) fn retained_sparks() -> argus_core::diagnostics::memory::Estimate {
    let mut size = argus_core::diagnostics::memory::Estimate::default();
    for cache in [&SPARKS, &DOTS] {
        cache.with_borrow(|images| {
            size.count += images.len();
            size.bytes += images.capacity() * size_of::<(u64, Arc<RenderImage>)>()
                + images
                    .iter()
                    .filter_map(|(_, i)| i.as_bytes(0))
                    .map(<[u8]>::len)
                    .sum::<usize>();
        });
    }
    size
}

pub(super) fn release_sparks(window: &mut Window) {
    for (_, image) in SPARKS.with_borrow_mut(std::mem::take) {
        let _ = window.drop_image(image);
    }
    for (_, image) in TOPOLOGY_SPARKS.with_borrow_mut(std::mem::take) {
        let _ = window.drop_image(image);
    }
    for (_, image) in DOTS.with_borrow_mut(std::mem::take) {
        let _ = window.drop_image(image);
    }
}

/// A table row's trend as an image `size` device pixels large: an area under
/// a line through `trend` (unknown readings at zero), scaled to `top`. A
/// trend drawn as vector paths kept the Windows renderer from caching the
/// rest of the window and from moving curves on the compositor: every frame
/// of a gliding chart on the same page was drawn whole.
pub(in crate::frontend) fn sparkline_image(
    trend: &[Option<f64>],
    top: f64,
    size: (u32, u32),
    density: f32,
    color: Hsla,
    window: &mut Window,
) -> Option<Arc<RenderImage>> {
    let rgba: Rgba = color.into();
    let key = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        trend.len().hash(&mut hasher);
        for v in trend {
            v.map(f64::to_bits).hash(&mut hasher);
        }
        top.to_bits().hash(&mut hasher);
        size.hash(&mut hasher);
        [density, rgba.r, rgba.g, rgba.b, rgba.a]
            .map(f32::to_bits)
            .hash(&mut hasher);
        hasher.finish()
    };
    let cached = SPARKS.with_borrow_mut(|sparks| {
        let index = sparks.iter().position(|(k, _)| *k == key)?;
        let entry = sparks.remove(index)?;
        let image = entry.1.clone();
        sparks.push_back(entry);
        Some(image)
    });
    if cached.is_some() {
        return cached;
    }
    let (width, height) = size;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    let (w, h) = (width as f32, height as f32);
    let safe_top = if top.is_finite() && top > 0. { top } else { 1. };
    let last = (trend.len().max(2) - 1) as f32;
    let at = |i: usize, v: f64| {
        let ratio = if v.is_finite() {
            (v / safe_top).clamp(0., 1.)
        } else {
            0.
        };
        (w * i as f32 / last, h - h * ratio as f32)
    };
    let mut area = tiny_skia::PathBuilder::new();
    let mut line = tiny_skia::PathBuilder::new();
    for (i, value) in trend.iter().enumerate() {
        let (x, y) = at(i, value.filter(|v| v.is_finite()).unwrap_or(0.));
        if i == 0 {
            area.move_to(x, h);
            line.move_to(x, y);
        } else {
            line.line_to(x, y);
        }
        area.line_to(x, y);
    }
    area.line_to(w, h);
    area.close();
    let paint = |opacity: f32| -> Option<tiny_skia::Paint<'static>> {
        Some(tiny_skia::Paint {
            shader: tiny_skia::Shader::SolidColor(tiny_skia::Color::from_rgba(
                rgba.r,
                rgba.g,
                rgba.b,
                rgba.a * opacity,
            )?),
            anti_alias: true,
            ..Default::default()
        })
    };
    if let Some(path) = area.finish() {
        pixmap.fill_path(
            &path,
            &paint(0.18)?,
            tiny_skia::FillRule::Winding,
            tiny_skia::Transform::identity(),
            None,
        );
    }
    if let Some(path) = line.finish() {
        let stroke = tiny_skia::Stroke {
            width: 1.25 * density,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        pixmap.stroke_path(
            &path,
            &paint(0.9)?,
            &stroke,
            tiny_skia::Transform::identity(),
            None,
        );
    }
    let mut pixels = pixmap.take();
    straight_bgra(&mut pixels);
    let buffer = image::RgbaImage::from_raw(width, height, pixels)?;
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
    let evicted = SPARKS.with_borrow_mut(|sparks| {
        sparks.push_back((key, image.clone()));
        let excess = sparks.len().saturating_sub(SPARKLINES);
        sparks
            .drain(..excess)
            .map(|(_, image)| image)
            .collect::<Vec<_>>()
    });
    for old in evicted {
        let _ = window.drop_image(old);
    }
    Some(image)
}

/// A compact topology sparkline. Unknown samples break the line instead of
/// being drawn as zero. Unlike table trends this never fills below a gap.
pub(in crate::frontend) fn topology_sparkline_image(
    trend: &[Option<f64>],
    size: (u32, u32),
    density: f32,
    color: Hsla,
    window: &mut Window,
) -> Option<Arc<RenderImage>> {
    let top = trend
        .iter()
        .flatten()
        .copied()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let rgba: Rgba = color.into();
    let key = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        trend.len().hash(&mut hasher);
        for value in trend {
            value.map(f64::to_bits).hash(&mut hasher);
        }
        size.hash(&mut hasher);
        [density, rgba.r, rgba.g, rgba.b, rgba.a]
            .map(f32::to_bits)
            .hash(&mut hasher);
        hasher.finish()
    };
    let cached = TOPOLOGY_SPARKS.with_borrow_mut(|sparks| {
        let index = sparks.iter().position(|(cached, _)| *cached == key)?;
        let entry = sparks.remove(index)?;
        let image = entry.1.clone();
        sparks.push_back(entry);
        Some(image)
    });
    if let Some(image) = cached {
        return Some(image);
    }
    let (width, height) = size;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    let (w, h) = (width as f32, height as f32);
    let last = (trend.len().max(2) - 1) as f32;
    let mut path = tiny_skia::PathBuilder::new();
    let mut drawing = false;
    for (index, value) in trend.iter().enumerate() {
        let Some(value) = value.filter(|value| value.is_finite() && *value >= 0.0) else {
            drawing = false;
            continue;
        };
        let x = w * index as f32 / last;
        let y = h - h * (value / top).clamp(0.0, 1.0) as f32;
        if !drawing {
            path.move_to(x, y);
            drawing = true;
        } else {
            path.line_to(x, y);
        }
    }
    let path = path.finish()?;
    let paint = tiny_skia::Paint {
        shader: tiny_skia::Shader::SolidColor(tiny_skia::Color::from_rgba(
            rgba.r,
            rgba.g,
            rgba.b,
            rgba.a * 0.85,
        )?),
        anti_alias: true,
        ..Default::default()
    };
    pixmap.stroke_path(
        &path,
        &paint,
        &tiny_skia::Stroke {
            width: 1.1 * density,
            line_join: tiny_skia::LineJoin::Round,
            line_cap: tiny_skia::LineCap::Round,
            ..Default::default()
        },
        tiny_skia::Transform::identity(),
        None,
    );
    let mut pixels = pixmap.take();
    straight_bgra(&mut pixels);
    let buffer = image::RgbaImage::from_raw(width, height, pixels)?;
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
    let evicted = TOPOLOGY_SPARKS.with_borrow_mut(|sparks| {
        sparks.push_back((key, image.clone()));
        let excess = sparks.len().saturating_sub(SPARKLINES);
        sparks
            .drain(..excess)
            .map(|(_, image)| image)
            .collect::<Vec<_>>()
    });
    for old in evicted {
        let _ = window.drop_image(old);
    }
    Some(image)
}

/// tiny-skia's premultiplied RGBA turned, in place, into the straight BGRA a
/// RenderImage holds. Most pixels are empty or repeat their neighbour (an
/// area's row shares one colour), so the division runs only where the colour
/// changes.
pub(super) fn straight_bgra(pixels: &mut [u8]) {
    let mut last = ([0u8; 4], [0u8; 4]);
    for out in pixels.as_chunks_mut::<4>().0 {
        let pixel = *out;
        if pixel[3] == 0 {
            continue;
        }
        if pixel != last.0 {
            // The same rounding as tiny-skia's own demultiply.
            let alpha = f64::from(pixel[3]) / 255.;
            let straight = |c: u8| (f64::from(c) / alpha + 0.5) as u8;
            last = (
                pixel,
                [
                    straight(pixel[2]),
                    straight(pixel[1]),
                    straight(pixel[0]),
                    pixel[3],
                ],
            );
        }
        *out = last.1;
    }
}
