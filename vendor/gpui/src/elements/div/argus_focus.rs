//! Argus patch: the outline of the control the keyboard is on.
use super::*;
use crate::{BorderStyle, Hsla, quad, transparent_black};

/// How the control that holds the keyboard is outlined while keys are in use:
/// a line along its edge and a thinner one inside that, in opposite colours,
/// so that one of them stands out from any fill. The application sets it as a
/// global; without it nothing is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FocusOutline {
    /// The 2 px line along the control's edge.
    pub outer: Hsla,
    /// The 1 px line inside it.
    pub inner: Hsla,
}

impl Global for FocusOutline {}

impl FocusOutline {
    const OUTER: Pixels = px(2.);
    const INNER: Pixels = px(1.);

    /// Paints the outline over what the control has painted, inside its
    /// bounds: around them a clipping parent would cut it off.
    pub(super) fn paint(
        self,
        bounds: Bounds<Pixels>,
        style: &Style,
        mirrored: bool,
        window: &mut Window,
    ) {
        let radii = style.painted_corner_radii(bounds.size, window.rem_size(), mirrored);
        let mut line = |inset: Pixels, width: Pixels, color: Hsla| {
            let bounds = bounds.dilate(-inset);
            // A control squeezed to nothing has no inside for a line.
            if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                return;
            }
            window.paint_quad(quad(
                bounds,
                radii.map(|radius| (*radius - inset).max(px(0.))),
                transparent_black(),
                width,
                color,
                BorderStyle::Solid,
            ));
        };
        line(px(0.), Self::OUTER, self.outer);
        line(Self::OUTER, Self::INNER, self.inner);
    }
}

impl Interactivity {
    /// The outline to paint over this element: it holds the keyboard, the last
    /// input was a key, and Enter or Space activates it. An element that shows
    /// its focus in a style of its own keeps to that, and so does a switch
    /// without a shape: the component library's rings its rounded track, a
    /// child of the box that has the focus.
    pub(super) fn focus_outline(
        &self,
        style: &Style,
        window: &Window,
        cx: &App,
    ) -> Option<FocusOutline> {
        let focus = self.tracked_focus_handle.as_ref()?;
        let rings_its_track = self.override_role == Some(accesskit::Role::Switch)
            && style.corner_radii == Default::default();
        (!self.click_listeners.is_empty()
            && self.focus_style.is_none()
            && self.focus_visible_style.is_none()
            && !rings_its_track
            && window.last_input_was_keyboard()
            && focus.is_focused(window))
        .then(|| cx.try_global::<FocusOutline>().copied())
        .flatten()
    }
}
