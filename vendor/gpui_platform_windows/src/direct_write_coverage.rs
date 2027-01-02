//! Experimental single-channel masks. DirectWrite still owns shaping, fallback,
//! variable axes and hinting. Only atlas misses reach the area rasterizer.
use gpui::{Bounds, DevicePixels, GrayscaleProfile, RenderGlyphParams};
use parking_lot::Mutex;
use vello_cpu::{
    Pixmap, RenderContext, Resources,
    color::palette::css,
    kurbo::{Affine, BezPath, Point, Shape, flatten},
    peniko::Fill,
};
use windows::{
    Win32::Graphics::{Direct2D::Common::*, DirectWrite::*},
    core::{ComObject, implement},
};
use windows_numerics::Vector2;

pub(super) fn raster_mode(
    params: &RenderGlyphParams,
    mode: DWRITE_RENDERING_MODE1,
    grid: DWRITE_GRID_FIT_MODE,
) -> (DWRITE_RENDERING_MODE1, DWRITE_GRID_FIT_MODE) {
    if !params.is_emoji
        && !params.subpixel_rendering
        && params.grayscale_profile == GrayscaleProfile::Soft
        && mode != DWRITE_RENDERING_MODE1_ALIASED
    {
        (
            DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC,
            DWRITE_GRID_FIT_MODE_DISABLED,
        )
    } else {
        (mode, grid)
    }
}

pub(super) fn hybrid(params: &RenderGlyphParams) -> bool {
    !params.is_emoji
        && !params.subpixel_rendering
        && params.grayscale_profile == GrayscaleProfile::Hybrid
        && (8.0..=128.0).contains(&(params.font_size.as_f32() * params.scale_factor))
}

pub(super) fn bounds(
    params: &RenderGlyphParams,
    native: Bounds<DevicePixels>,
) -> Bounds<DevicePixels> {
    // Grid fitting can pull an edge inwards. Leave the original mask intact
    // if the design outline would need more than this gutter.
    if hybrid(params) && !native.is_empty() {
        native.dilate(DevicePixels(1))
    } else {
        native
    }
}

#[derive(Default)]
struct Outline {
    path: BezPath,
    alternate: bool,
    invalid: bool,
}

#[implement(ID2D1SimplifiedGeometrySink)]
struct Sink(Mutex<Outline>);

fn point(p: &Vector2) -> Point {
    Point::new(f64::from(p.X), f64::from(p.Y))
}

impl ID2D1SimplifiedGeometrySink_Impl for Sink_Impl {
    fn SetFillMode(&self, mode: D2D1_FILL_MODE) {
        self.0.lock().alternate = mode == D2D1_FILL_MODE_ALTERNATE;
    }

    fn SetSegmentFlags(&self, _: D2D1_PATH_SEGMENT) {}

    fn BeginFigure(&self, start: &Vector2, _: D2D1_FIGURE_BEGIN) {
        self.0.lock().path.move_to(point(start));
    }

    fn AddLines(&self, points: *const Vector2, count: u32) {
        if count == 0 {
            return;
        }
        let mut out = self.0.lock();
        if points.is_null() || count > 16384 || out.path.elements().len() + count as usize > 16384 {
            out.invalid = true;
            return;
        }
        // DirectWrite owns this array for the duration of the sink callback.
        for p in unsafe { std::slice::from_raw_parts(points, count as usize) } {
            out.path.line_to(point(p));
        }
    }

    fn AddBeziers(&self, segments: *const D2D1_BEZIER_SEGMENT, count: u32) {
        if count == 0 {
            return;
        }
        let mut out = self.0.lock();
        if segments.is_null() || count > 16384 || out.path.elements().len() + count as usize > 16384
        {
            out.invalid = true;
            return;
        }
        // DirectWrite owns this array for the duration of the sink callback.
        for s in unsafe { std::slice::from_raw_parts(segments, count as usize) } {
            out.path
                .curve_to(point(&s.point1), point(&s.point2), point(&s.point3));
        }
    }

    fn EndFigure(&self, _: D2D1_FIGURE_END) {
        self.0.lock().path.close_path();
    }

    fn Close(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

fn outline(run: &DWRITE_GLYPH_RUN) -> Option<Outline> {
    let sink = ComObject::new(Sink(Mutex::default()));
    let interface = sink.to_interface::<ID2D1SimplifiedGeometrySink>();
    // The run is borrowed synchronously from with_glyph_run. In particular,
    // its face is the exact instance used by layout, including simulations.
    unsafe {
        run.fontFace
            .as_ref()?
            .GetGlyphRunOutline(
                run.fontEmSize,
                run.glyphIndices,
                None,
                None,
                1,
                false,
                false,
                &interface,
            )
            .ok()?;
        interface.Close().ok()?;
    }
    let out = std::mem::take(&mut *sink.get().0.lock());
    (!out.invalid && !out.path.is_empty() && out.path.is_finite()).then_some(out)
}

fn area(out: Outline, offset: (f64, f64), width: u16, height: u16) -> Option<Pixmap> {
    let path = Affine::translate(offset) * out.path;
    let rect = path.bounding_box();
    if rect.x0 < -0.001
        || rect.y0 < -0.001
        || rect.x1 > f64::from(width) + 0.001
        || rect.y1 > f64::from(height) + 0.001
    {
        return None;
    }
    let mut fine = BezPath::new();
    flatten(path.iter(), 1.0 / 256.0, |el| fine.push(el));
    let mut ctx = RenderContext::new(width, height);
    if out.alternate {
        ctx.set_fill_rule(Fill::EvenOdd);
    }
    ctx.set_paint(css::WHITE);
    ctx.fill_path(&fine);
    ctx.flush();
    let mut target = Pixmap::new(width, height);
    ctx.render(&mut target, &mut Resources::new());
    Some(target)
}

// Preserve the native grid where moving a thin stem by a pixel would leave
// two faint edges. Trust the outline progressively more as the em grows.
// The correction steepens midtones while keeping the endpoints fixed.
fn combine(native: u8, area: u8, trust: f32, guard: f32) -> u8 {
    let n = f32::from(native) / 255.0;
    let delta = (f32::from(area) - f32::from(native)) / 255.0;
    let a = n + delta * trust * (1.0 - guard * delta.abs());
    let corrected = a + 0.16 * a * (1.0 - a) * (2.0 * a - 1.0);
    (corrected * 255.0).round() as u8
}

pub(super) fn refine(
    run: &DWRITE_GLYPH_RUN,
    origin: Vector2,
    mode: DWRITE_RENDERING_MODE1,
    grid: DWRITE_GRID_FIT_MODE,
    bounds: Bounds<DevicePixels>,
    native: &mut [u8],
) {
    let (w, h) = (bounds.size.width.0, bounds.size.height.0);
    if mode == DWRITE_RENDERING_MODE1_ALIASED || !(1..=256).contains(&w) || !(1..=256).contains(&h)
    {
        return;
    }
    let offset = (
        f64::from(origin.X) - f64::from(bounds.origin.x.0),
        f64::from(origin.Y) - f64::from(bounds.origin.y.0),
    );
    let Some(mask) = outline(run).and_then(|path| area(path, offset, w as u16, h as u16)) else {
        return;
    };
    if !mask.data().iter().any(|p| p.a != 0) {
        return;
    }
    let large = ((run.fontEmSize - 14.0) / 14.0).clamp(0., 1.);
    let (trust, guard) = if grid == DWRITE_GRID_FIT_MODE_DISABLED {
        (1., 0.)
    } else if mode == DWRITE_RENDERING_MODE1_NATURAL {
        (0.24 + 0.24 * large, 0.9)
    } else {
        (0.45 + 0.55 * large, 0.72 * (1. - large))
    };
    for (n, a) in native.iter_mut().zip(mask.data()) {
        *n = combine(*n, a.a, trust, guard);
    }
}

#[cfg(test)]
mod tests {
    use super::{Outline, area, combine};
    use vello_cpu::kurbo::BezPath;

    #[test]
    fn area_keeps_fractional_edges_and_rejects_clipping() {
        let square = || {
            let mut path = BezPath::new();
            path.move_to((0., 0.));
            path.line_to((1., 0.));
            path.line_to((1., 1.));
            path.line_to((0., 1.));
            path.close_path();
            Outline {
                path,
                ..Default::default()
            }
        };
        let mask = area(square(), (0.25, 0.), 2, 1).unwrap();
        assert!(mask.data()[0].a.abs_diff(191) <= 1);
        assert!(mask.data()[1].a.abs_diff(64) <= 1);
        assert!(area(square(), (-0.25, 0.), 2, 1).is_none());
    }

    #[test]
    fn hint_guard_protects_moved_stems_but_area_can_take_over() {
        assert_eq!(combine(0, 0, 0.24, 0.9), 0);
        assert_eq!(combine(255, 255, 1., 0.), 255);
        assert!(combine(255, 0, 0.24, 0.9) > 245);
        assert!(combine(0, 255, 0.24, 0.9) < 10);
        assert_eq!(combine(255, 0, 1., 0.), 0);
        assert!(combine(128, 200, 0.45, 0.72) > 128);
    }
}
