//! Argus patch: the scroll regions a scene reports, the geometry of retained
//! bars and the area-filter modes of polychrome sprites.
use super::*;

/// A linear opacity ramp for a solid, full-window overlay. The same clock
/// drives compositor animation, ordinary painting and reversals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayFade {
    /// Start of the full zero-to-one (or one-to-zero) ramp.
    pub start: std::time::Instant,
    /// Time to traverse the whole ramp.
    pub duration: std::time::Duration,
    /// Whether the fill is appearing.
    pub showing: bool,
}

impl OverlayFade {
    /// Start a ramp at the opacity already on screen, keeping its full-range speed.
    pub fn from_level(
        start: std::time::Instant,
        duration: std::time::Duration,
        showing: bool,
        level: f32,
    ) -> Self {
        let progress = if showing { level } else { 1. - level };
        Self {
            start: start - duration.mul_f64(progress.clamp(0., 1.).into()),
            duration,
            showing,
        }
    }

    /// Fraction of the fill's opacity and whether the ramp is still moving.
    pub fn sample(self, now: std::time::Instant) -> (f32, bool) {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= self.duration {
            return (f32::from(self.showing), false);
        }
        let t = elapsed.as_secs_f32() / self.duration.as_secs_f32();
        (if self.showing { t } else { 1. - t }, true)
    }
}

impl Scene {
    /// Carry the full tint and clock through cached paint so a flat frame or
    /// image readback has the opacity for this replay.
    pub(crate) fn insert_fading_quad(&mut self, fade: OverlayFade, quad: Quad) {
        let mut sampled = quad;
        sampled.background = quad
            .background
            .opacity(fade.sample(std::time::Instant::now()).0);
        let mut primitive = Primitive::Quad(sampled);
        if let Some(transform) = self.transform_stack.last() {
            primitive = transform.apply(&primitive);
        }
        self.place_primitive(primitive, false);
        self.paint_operations
            .push(PaintOperation::FadingQuad(fade, quad));
    }
}

/// Argus: a scroll container of a scene. A renderer can compare its offset
/// with the last scene's: content that moved by whole device pixels inside
/// `clip` may be copied there, after checking that the primitives agree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollRegion {
    /// Stable while the container keeps its scroll state.
    pub id: usize,
    /// Where the container shows its content, in device pixels.
    pub clip: Bounds<ScaledPixels>,
    /// How far its content is scrolled, in device pixels.
    pub offset: Point<ScaledPixels>,
}

/// Physical geometry shared by the normal shader and compositor bar cache.
#[derive(Clone, Copy, Debug)]
pub struct RetainedBar {
    /// Pixel-aligned sides and bottom, with a fractional top.
    pub bounds: Bounds<ScaledPixels>,
    /// Top of the reserved track.
    pub ceiling: ScaledPixels,
    /// Full-strength bar color.
    pub color: Hsla,
}

impl RetainedBar {
    /// The quad and compositor geometry for a bar under its paint transform.
    pub(crate) fn placed(
        mut self,
        source: Quad,
        transform: Option<VisualTransform>,
    ) -> (Quad, Self) {
        let Some(t) = transform else {
            return (source, self);
        };
        let Primitive::Quad(mut quad) = t.apply(&Primitive::Quad(source)) else {
            unreachable!()
        };
        self.bounds = t.bounds(self.bounds);
        self.ceiling = self.ceiling * t.scale_y + t.offset.y;
        self.color = self.color.opacity(t.opacity);
        if let Some((bounds, fill)) = self.paint() {
            quad.bounds = bounds;
            quad.background = fill;
        }
        (quad, self)
    }

    /// Geometry and coverage ramp for the antialiased leading edge.
    pub fn paint(self) -> Option<(Bounds<ScaledPixels>, Background)> {
        let Self {
            bounds,
            ceiling,
            color,
        } = self;
        let top = bounds.top().0.min(bounds.bottom().0);
        if bounds.size.width.0 <= 0. || bounds.bottom().0 - top < 1. / 256. {
            return None;
        }
        let start = (top - 0.5).max(ceiling.0.min(top + 1e-3).floor());
        let height = bounds.bottom().0 - start;
        let fill = crate::linear_gradient(
            180.,
            crate::linear_color_stop(color.opacity(0.), (top - 0.5 - start) / height),
            crate::linear_color_stop(color, (top + 0.5 - start) / height),
        )
        .coverage_ramp();
        Some((
            Bounds::from_corners(
                point(bounds.left(), ScaledPixels(start)),
                bounds.bottom_right(),
            ),
            fill,
        ))
    }
}

impl PolychromeSprite {
    /// Sample the image by the area each pixel covers, with premultiplied
    /// texels, instead of bilinearly: for rasters drawn at fractional positions
    /// from more texels than pixels (Windows renderer).
    pub const AREA_FILTER: u32 = 1;

    /// Area-filter an image whose RGB channels are already multiplied by alpha.
    /// The Windows renderer combines adjacent texels with hardware linear sampling.
    pub const PREMULTIPLIED_AREA_FILTER: u32 = 2;

    /// Blend the filtered image with the scene before presentation. A platform
    /// may move cached pixels if they already include their opaque backdrop.
    pub const IN_SCENE_AREA_FILTER: u32 = 3;

    /// Area-filter a straight-alpha image whose bounds are fixed for this paint.
    pub const STATIC_AREA_FILTER: u32 = 4;

    /// Area-filter a premultiplied image whose bounds are fixed for this paint.
    pub const STATIC_PREMULTIPLIED_AREA_FILTER: u32 = 5;

    /// Whether the painter reserved a layer for bounds-only animation.
    pub fn has_retained_bounds(&self) -> bool {
        matches!(
            self.pad,
            Self::AREA_FILTER | Self::PREMULTIPLIED_AREA_FILTER | Self::IN_SCENE_AREA_FILTER
        )
    }
}
