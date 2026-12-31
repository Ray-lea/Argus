//! A box that shows only part of what it holds on purpose: a layer that
//! follows a list's scrolling, a preview cut short at its height. A text
//! audit takes what the box's edges cut off along the axes it is given for
//! text out of view, as it does for a scroll container's
//! (`Window::with_scroll_mask`), rather than for text that does not fit.
use gpui_kit::*;

/// `child`, which the clip of the box it is drawn in shows only part of on
/// purpose: down where `axes.y` is set, across where `axes.x` is.
pub(super) fn partly_shown(child: impl IntoElement, axes: Point<bool>) -> PartlyShown {
    PartlyShown {
        child: child.into_any_element(),
        axes,
    }
}

pub(super) struct PartlyShown {
    child: AnyElement,
    axes: Point<bool>,
}

impl Element for PartlyShown {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let clip = window.content_mask();
        window.with_scroll_mask(Some(clip), self.axes, |window| {
            self.child.prepaint(window, cx)
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// `child` at its own size, or drawn smaller where `room` does not hold it,
/// text, lines and all: as small as `least`, and cut short at the end and the
/// bottom where even that is too large. It takes the room it is drawn in, no
/// more. Nothing inside it takes the pointer.
pub(super) fn fitted(child: impl IntoElement, room: Size<f32>, least: f32) -> Fitted {
    Fitted {
        child: child.into_any_element(),
        room,
        least,
        scale: 1.,
        whole: true,
        own: Size::default(),
        laid: Point::default(),
    }
}

pub(super) struct Fitted {
    child: AnyElement,
    room: Size<f32>,
    least: f32,
    scale: f32,
    whole: bool,
    /// How large it is by itself, and where it was laid out.
    own: Size<f32>,
    laid: Point<f32>,
}

impl Fitted {
    /// Keeps its size where it is but too high, and is cut short there: for
    /// things beside each other whose sizes are to compare.
    pub fn cut_low(mut self) -> Self {
        self.whole = false;
        self
    }
}

/// How much smaller something `wide` is drawn in `room`.
fn scale_in(room: f32, wide: f32, least: f32) -> f32 {
    if wide <= room || wide <= 0. {
        return 1.;
    }
    (room / wide).clamp(least, 1.)
}

/// Where something `long` is laid out along one axis for what shows of it at
/// `scale` from `at` to lie within the `mask` as it is laid out: masks cut it
/// before it is made smaller.
fn laid_out(at: f32, long: f32, scale: f32, mask: [f32; 2]) -> f32 {
    let seen = [at.max(mask[0]), (at + long * scale).min(mask[1])];
    let [from, to] = seen.map(|edge| (edge - at) / scale);
    let start = at - (at + to - mask[1]).max(0.);
    start + (mask[0] - start - from).max(0.)
}

/// What stays where it is as something laid out from `laid` is drawn from
/// `at` at `scale`.
fn anchor(at: f32, laid: f32, scale: f32) -> f32 {
    if scale == 1. {
        return at;
    }
    (at - laid * scale) / (1. - scale)
}

impl Element for Fitted {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let space = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let own = self.child.layout_as_root(space, window, cx).map(f32::from);
        self.own = own;
        self.scale = scale_in(self.room.width, own.width, self.least);
        if self.whole {
            let down = scale_in(self.room.height, own.height, self.least);
            self.scale = self.scale.min(down);
        }
        let taken = size(
            (own.width * self.scale).min(self.room.width),
            (own.height * self.scale).min(self.room.height),
        );
        let style = Style {
            size: taken.map(|side| px(side).into()),
            flex_shrink: 0.,
            ..Default::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let clip = window.content_mask();
        let mask = clip.bounds;
        let across = [mask.left(), mask.right()].map(f32::from);
        let down = [mask.top(), mask.bottom()].map(f32::from);
        let at = bounds.origin.map(f32::from);
        self.laid = point(
            laid_out(at.x, self.own.width, self.scale, across),
            laid_out(at.y, self.own.height, self.scale, down),
        );
        window.with_scroll_mask(Some(clip), point(true, true), |window| {
            self.child.prepaint_at(self.laid.map(px), window, cx)
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let smaller = LiveTransform::new(LiveTransformValue::zoom(self.scale, 1.));
        let at = bounds.origin.map(f32::from);
        let about = point(
            px(anchor(at.x, self.laid.x, self.scale)),
            px(anchor(at.y, self.laid.y, self.scale)),
        );
        let shown = bounds.intersect(&window.content_mask().bounds);
        window.with_visual_clip(shown, |window| {
            window.with_live_transform(&smaller, about, |window| self.child.paint(window, cx))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{anchor, laid_out, scale_in};

    #[test]
    fn what_fits_keeps_its_size_and_the_rest_is_no_smaller_than_it_may() {
        assert_eq!(scale_in(200., 150., 0.7), 1.);
        assert_eq!(scale_in(150., 200., 0.7), 0.75);
        assert_eq!(scale_in(100., 200., 0.7), 0.7);
        assert_eq!(scale_in(100., 0., 0.7), 1.);
    }

    #[test]
    fn what_shows_of_something_smaller_is_not_cut_as_it_is_laid_out() {
        // Where its own size fits it stays, and it does at that size.
        assert_eq!(laid_out(20., 100., 0.5, [0., 300.]), 20.);
        assert_eq!(laid_out(-20., 100., 1., [0., 300.]), -20.);
        // Near the end it is laid out before it.
        assert_eq!(laid_out(240., 100., 0.5, [0., 300.]), 200.);
        // Half out of sight, the half that shows is within.
        let at = laid_out(280., 100., 0.5, [0., 300.]);
        assert_eq!(at + 20. / 0.5, 300.);
        let at = laid_out(-60., 200., 0.5, [0., 120.]);
        assert!(at + 60. / 0.5 >= 0. && at + 200. <= 120.);
        // Drawn about its anchor, its start is where it belongs.
        let about = anchor(240., 200., 0.5);
        assert_eq!(about + (200. - about) * 0.5, 240.);
    }
}
