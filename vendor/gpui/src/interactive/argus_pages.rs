//! Argus patch: wheel deltas in pages, from a wheel set to scroll one screen
//! at a time (Windows' `WHEEL_PAGESCROLL`).
use super::ScrollDelta;
use crate::{Pixels, Point, Size, point, px};

/// The share of a scroller's visible extent that a page of wheel scrolling
/// moves, as in Chromium (cc's `kMinFractionToStepWhenPaging`): the last
/// lines of one page are still in view at the top of the next.
const PAGE_FRACTION: f32 = 0.875;

/// The lines a page counts as where the extent is unknown: the default notch.
const LINES_WITHOUT_EXTENT: f32 = 3.;

impl ScrollDelta {
    /// Argus patch: converts this delta into pixels for a scroller whose
    /// visible area is `page` large. A page moves 87.5% of that extent along
    /// its axis, as in Chromium, cut to whole device pixels at `scale_factor`:
    /// a glide lands on them (`smooth_scroll`), so a step between them would
    /// leave a pixel to go after paging down and back up as far. Lines and
    /// pixels convert as in [`Self::pixel_delta`]. A caller that turns an
    /// upright wheel into sideways scrolling passes its width as the height too.
    pub fn pixel_delta_in(
        &self,
        line_height: Pixels,
        page: Size<Pixels>,
        scale_factor: f32,
    ) -> Point<Pixels> {
        match self {
            ScrollDelta::Pages(pages) => {
                let step = |extent: Pixels| {
                    let device = (f32::from(extent) * scale_factor * PAGE_FRACTION).floor();
                    device / scale_factor
                };
                point(
                    px(step(page.width) * pages.x),
                    px(step(page.height) * pages.y),
                )
            }
            _ => self.pixel_delta(line_height),
        }
    }
}

/// Pages in pixels for code that does not know the extent of what it moves
/// ([`ScrollDelta::pixel_delta`]): a page counts as the default notch, so a
/// zoom, or a scroller that knows nothing of pages, moves as far as for an
/// ordinary wheel instead of not at all or to its end.
pub(super) fn without_extent(pages: Point<f32>, line_height: Pixels) -> Point<Pixels> {
    point(
        line_height * (pages.x * LINES_WITHOUT_EXTENT),
        line_height * (pages.y * LINES_WITHOUT_EXTENT),
    )
}

/// [`ScrollDelta::coalesce`] of two page deltas: as for lines, an axis adds
/// up while the signs agree, and the later delta wins when they differ.
pub(super) fn coalesce(a: Point<f32>, b: Point<f32>) -> Point<f32> {
    let axis = |a: f32, b: f32| if a.signum() == b.signum() { a + b } else { b };
    point(axis(a.x, b.x), axis(a.y, b.y))
}
