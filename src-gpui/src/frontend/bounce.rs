//! Scrollers that stretch past their ends under a touchpad or a finger, as
//! Edge's do on Windows (`ScrollBounce`), while their bars stay in place.
//!
//! The stretch moves a scroller's bounds along with its content, and a bar
//! is placed from those bounds. A bar drawn after the scroller (the tables')
//! takes how far it is stretched, noted once the scroller is placed; one
//! drawn inside the scroller takes where its top is unstretched, noted before
//! its content is placed (`bouncing`). A wheel notch only scrolls, and
//! reduced motion stops the stretch.
use super::*;

/// How to place a stretching scroller without its stretch.
#[derive(Clone)]
pub(in crate::frontend) enum Stretch {
    /// How far it is stretched, for a bar drawn after it.
    By(Rc<Cell<Pixels>>),
    /// Where its top is unstretched, for a bar drawn inside it.
    Top(Rc<Cell<Option<Pixels>>>),
}

impl Stretch {
    /// For a bar drawn inside a scroller that `bouncing` wraps.
    pub(in crate::frontend) fn inside() -> Self {
        Self::Top(Rc::default())
    }

    /// `bounds`, the scroller's as its handle has them, without the stretch.
    pub(in crate::frontend) fn unstretched(&self, mut bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        match self {
            Self::By(stretch) => bounds.origin.y -= stretch.get(),
            Self::Top(top) => {
                if let Some(top) = top.get() {
                    bounds.origin.y = top;
                }
            }
        }
        bounds
    }
}

/// `scroller`, tracked by `handle`, stretching past its ends; a `Top`
/// stretch learns where it sits unstretched, for the bar inside it
/// (`Scrollbar::stretch`).
pub(in crate::frontend) fn bouncing(
    id: impl Into<ElementId>,
    handle: &ScrollHandle,
    scroller: impl IntoElement,
    stretch: &Stretch,
) -> Steady {
    Steady {
        // The scroller scrolls itself, so a wheel notch glides as it did
        // (`smooth_scroll`); only what it cannot scroll stretches its ends,
        // which takes the touchpad's lift (`direct_manipulation_lift.rs`).
        // The tables leave scrolling to the bounce: their wheel glides
        // through `scrollbar::wheel_glide` first.
        child: gpui_kit::base::ScrollBounce::new(id, handle, scroller)
            .enabled(true)
            .scroll_wheel(false)
            .into_any_element(),
        top: match stretch {
            Stretch::Top(top) => Some(top.clone()),
            Stretch::By(_) => None,
        },
    }
}

/// Notes where its child is laid out before the child places itself, which
/// a stretch moves.
pub(in crate::frontend) struct Steady {
    child: AnyElement,
    top: Option<Rc<Cell<Option<Pixels>>>>,
}

impl Element for Steady {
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
        // The child's own layout: this takes no room of its own.
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(top) = &self.top {
            top.set(Some(bounds.top()));
        }
        self.child.prepaint(window, cx);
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
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::Stretch;
    use gpui_kit::gpui::{Bounds, point, px, size};
    use std::cell::Cell;
    use std::rc::Rc;

    fn stretched() -> Bounds<gpui_kit::gpui::Pixels> {
        Bounds::new(point(px(10.), px(130.)), size(px(200.), px(400.)))
    }

    #[test]
    fn a_stretch_by_a_distance_moves_the_top_back_by_it() {
        let stretch = Stretch::By(Rc::new(Cell::new(px(30.))));
        let bounds = stretch.unstretched(stretched());
        assert_eq!(bounds.origin, point(px(10.), px(100.)));
        assert_eq!(bounds.size, stretched().size);
    }

    #[test]
    fn a_noted_top_replaces_the_stretched_one() {
        let stretch = Stretch::Top(Rc::new(Cell::new(Some(px(100.)))));
        assert_eq!(stretch.unstretched(stretched()).top(), px(100.));
    }

    #[test]
    fn without_a_noted_top_the_bounds_stay() {
        let stretch = Stretch::Top(Rc::new(Cell::new(None)));
        assert_eq!(stretch.unstretched(stretched()), stretched());
    }
}
