//! Argus patch: the part of a mirrored interface that keeps its physical
//! direction (see `crate::taffy`'s `argus_mirror`).
use super::*;

impl Window {
    /// Lays out what the node `layout_id` holds left to right, in a right-to-left
    /// interface as in any other: a chart and the marks over it. Call it in
    /// the frame the node was requested, before layout is computed.
    pub fn keep_physical_layout(&mut self, layout_id: LayoutId) {
        // Left to right, every node keeps its place: nothing to mark.
        if !crate::is_right_to_left_interface() {
            return;
        }
        if let Some(engine) = self.layout_engine.as_mut() {
            engine.keep_physical(layout_id);
        }
    }

    /// Whether the children of the node `layout_id`, whose bounds were
    /// fetched this frame, are mirrored.
    pub(crate) fn mirrors_children(&self, layout_id: LayoutId) -> bool {
        self.layout_engine
            .as_ref()
            .is_some_and(|engine| engine.mirrors_children(layout_id))
    }

    /// Whether the node `layout_id`, whose bounds were fetched this frame, is
    /// mirrored as a box.
    pub(crate) fn mirrors_box(&self, layout_id: LayoutId) -> bool {
        self.layout_engine
            .as_ref()
            .is_some_and(|engine| engine.mirrors_box(layout_id))
    }
}

thread_local! {
    /// The lane whose roots are mirrored (`Window::mirror_roots_in`), while
    /// none of them is being prepainted.
    static ROOT_LANE: std::cell::Cell<Option<Bounds<Pixels>>> = const { std::cell::Cell::new(None) };
    /// The width of the root laid out last in the lane.
    static ROOT_WIDTH: std::cell::Cell<Pixels> = const { std::cell::Cell::new(Pixels::ZERO) };
}

impl Window {
    /// From now until `None`, in a right-to-left interface: a layout root
    /// prepainted at an origin left of `lane`'s right edge, which its caller
    /// worked out from the lane's left edge, goes to the mirror of that place
    /// in the lane. The table component places its row cells that way
    /// (`TableRowCells`), where layout, which mirrors everything else, does
    /// not reach. Roots inside such a root keep their origin.
    pub fn mirror_roots_in(&mut self, lane: Option<Bounds<Pixels>>) {
        ROOT_LANE.set(lane.filter(|_| crate::is_right_to_left_interface()));
    }
}

/// Notes the size a root was laid out at (`AnyElement::layout_as_root`).
pub(crate) fn note_root_width(width: Pixels) {
    if ROOT_LANE.get().is_some() {
        ROOT_WIDTH.set(width);
    }
}

/// The origin a root prepainted at `origin` goes to, and the lane to
/// restore once it is prepainted (`resume_roots`).
pub(crate) fn root_origin(origin: Point<Pixels>) -> (Point<Pixels>, Option<Bounds<Pixels>>) {
    match ROOT_LANE.get() {
        Some(lane) if origin.x < lane.right() => {
            ROOT_LANE.set(None);
            let x = lane.left() + lane.right() - origin.x - ROOT_WIDTH.get();
            (point(x, origin.y), Some(lane))
        }
        _ => (origin, None),
    }
}

pub(crate) fn resume_roots(lane: Option<Bounds<Pixels>>) {
    if lane.is_some() {
        ROOT_LANE.set(lane);
    }
}
