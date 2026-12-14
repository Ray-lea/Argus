//! Places in a right-to-left interface, which GPUI lays out as the mirror
//! image of a left-to-right one (`set_right_to_left_interface`).
//!
//! Most of the interface mirrors by itself. Three kinds of place do not:
//! an element put where something was measured or drawn (the mark under the
//! chosen tab, a menu at the pointer, a tip over a point of a chart) already
//! has its place in the mirrored window, and goes there with `left_at`; a
//! chart and the marks over it keep their time axis left to right, as the
//! curves drawn in them do, inside `physical`; a figure with its unit reads
//! left to right at the start of its line, inside `left_to_right`.
use super::*;

/// Placing an element at an x already in the window's direction.
pub(in crate::frontend) trait PlacedAt: Styled + Sized {
    /// `left`, at `x` from the container's left edge as it is drawn.
    fn left_at(self, x: impl Into<Length> + Clone) -> Self {
        if gpui_kit::gpui::is_right_to_left_interface() {
            self.right(x)
        } else {
            self.left(x)
        }
    }
}

impl<T: Styled> PlacedAt for T {}

/// `child`, a figure with its unit or the like, read left to right in any
/// interface and placed at the start of its line in the interface's
/// direction.
pub(in crate::frontend) fn left_to_right(child: impl IntoElement) -> Div {
    div().flex().child(physical(child))
}

/// `child`, whose content is laid out left to right in any interface.
pub(in crate::frontend) fn physical(child: impl IntoElement) -> Physical {
    Physical {
        child: child.into_any_element(),
    }
}

pub(in crate::frontend) struct Physical {
    child: AnyElement,
}

impl Element for Physical {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let id = self.child.request_layout(window, cx);
        window.keep_physical_layout(id);
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        gpui_kit::gpui::paint_physical(|| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        gpui_kit::gpui::paint_physical(|| self.child.paint(window, cx));
    }
}

/// Arrow key `key` as it would move in a left-to-right interface: right to
/// left, where the interface is its mirror image, "left" goes forward
/// (toward a submenu, a wider pane on the right) and "right" back.
pub(in crate::frontend) fn logical_key(key: &str) -> &str {
    match key {
        "left" if gpui_kit::gpui::is_right_to_left_interface() => "right",
        "right" if gpui_kit::gpui::is_right_to_left_interface() => "left",
        other => other,
    }
}

/// `x`, a pointer's x or how far it moved to the right, measured the way a
/// left-to-right interface runs: right to left, negated, so that a move
/// toward the end of the line grows it there too.
pub(in crate::frontend) fn logical_x(x: Pixels) -> f32 {
    if gpui_kit::gpui::is_right_to_left_interface() {
        -f32::from(x)
    } else {
        f32::from(x)
    }
}
