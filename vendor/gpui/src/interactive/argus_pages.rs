//! Argus patch: wheel deltas in pages, from a wheel set to scroll one screen
//! at a time (Windows' `WHEEL_PAGESCROLL`).
use super::{ScrollDelta, ScrollEvent, ScrollSource};
use crate::{Pixels, Point, Size, point, px};

/// The share of a scroller's visible extent that a page of wheel scrolling
/// moves, as in Chromium (cc's `kMinFractionToStepWhenPaging`): the last
/// lines of one page are still in view at the top of the next.
const PAGE_FRACTION: f32 = 0.875;

/// The lines a page counts as where the extent is unknown: the default notch.
const LINES_WITHOUT_EXTENT: f32 = 3.;

impl ScrollEvent {
    /// Keep the upstream two-variant ScrollDelta API. Listeners that only
    /// understand pixels and lines see the usual three lines per notch.
    pub fn page_wheel(pages: Point<f32>) -> Self {
        Self {
            source: ScrollSource::PageWheel,
            delta: ScrollDelta::Lines(pages * LINES_WITHOUT_EXTENT),
            ..Self::default()
        }
    }

    /// Page-aware scrollers use their own viewport for the actual distance.
    pub fn page_delta(&self) -> Option<Point<f32>> {
        match (self.source, self.delta) {
            (ScrollSource::PageWheel, ScrollDelta::Lines(lines)) => {
                Some(lines / LINES_WITHOUT_EXTENT)
            }
            _ => None,
        }
    }

    /// Argus patch: converts this delta into pixels for a scroller whose
    /// visible area is `page` large. A page moves 87.5% of that extent along
    /// its axis, as in Chromium, cut to whole device pixels at `scale_factor`:
    /// a glide lands on them (`smooth_scroll`), so a step between them would
    /// leave a pixel to go after paging down and back up as far. Lines and
    /// pixels convert as in [`ScrollDelta::pixel_delta`]. A caller that turns an
    /// upright wheel into sideways scrolling passes its width as the height too.
    pub fn pixel_delta_in(
        &self,
        line_height: Pixels,
        page: Size<Pixels>,
        scale_factor: f32,
    ) -> Point<Pixels> {
        let Some(pages) = self.page_delta() else {
            return self.delta.pixel_delta(line_height);
        };
        Self::page_pixels(pages, page, scale_factor)
    }

    pub(crate) fn page_pixels(
        pages: Point<f32>,
        page: Size<Pixels>,
        scale_factor: f32,
    ) -> Point<Pixels> {
        let step = |extent: Pixels| {
            let device = (f32::from(extent) * scale_factor * PAGE_FRACTION).floor();
            device / scale_factor
        };
        point(
            px(step(page.width) * pages.x),
            px(step(page.height) * pages.y),
        )
    }
}
