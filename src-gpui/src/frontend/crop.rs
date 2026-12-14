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
