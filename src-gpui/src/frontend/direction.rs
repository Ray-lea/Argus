//! What a right-to-left interface does not mirror. Charts run time rightward
//! and keep their axes where the data is drawn; the layout of everything else
//! mirrors (`gpui::set_right_to_left`, set with the language).
use gpui_kit::gpui::with_left_to_right;
use gpui_kit::*;

/// An inset from the left edge of the box a position was measured in.
/// `left` is a start edge in a right-to-left layout and counts from the
/// right there; a position measured from the left edge (an anchor's bounds, a
/// pointer, a pixel offset computed from where something was drawn) is
/// physical, and takes this instead.
pub(super) trait PhysicalEdge: Styled + Sized {
    fn physical_left(self, x: impl Into<Length> + Clone) -> Self {
        if gpui_kit::gpui::right_to_left() {
            self.right(x)
        } else {
            self.left(x)
        }
    }
}

impl<T: Styled> PhysicalEdge for T {}

/// `child` laid out, prepainted and painted left to right, whatever the
/// interface direction.
pub(super) fn left_to_right(child: impl IntoElement) -> LeftToRight {
    LeftToRight {
        child: child.into_any_element(),
    }
}

pub(super) struct LeftToRight {
    child: AnyElement,
}

impl Element for LeftToRight {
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
        (
            with_left_to_right(|| self.child.request_layout(window, cx)),
            (),
        )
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
        with_left_to_right(|| self.child.prepaint(window, cx));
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
        with_left_to_right(|| self.child.paint(window, cx));
    }
}
