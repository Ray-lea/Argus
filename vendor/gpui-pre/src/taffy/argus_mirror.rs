//! Argus patch: a right-to-left interface lays out as the mirror image of a
//! left-to-right one.
//!
//! Taffy has no writing direction. While the interface is in a right-to-left
//! language (`set_right_to_left_interface`), each node sits at the mirror of
//! its place in its parent: its distance from the parent's left edge becomes
//! its distance from the right edge. Rows run from the right, a start margin
//! or padding lands on the right, and an absolutely placed node moves to the
//! other side. Bounds come from here for painting and hit testing alike.
//!
//! A node marked physical (`Window::keep_physical_layout`) is placed like any
//! other, but what it holds is laid out left to right: a chart and the marks
//! over it, which follow its time axis, or an element placed where something
//! was measured or drawn.
use super::LayoutId;
use crate::{Pixels, Point, is_right_to_left_interface};
use collections::{FxHashMap, FxHashSet};


/// The offset a scrolled container moves its content by. A mirrored container
/// overflows to the left, so the same scroll position moves its content the
/// other way: the start of the content is at the right edge, and scrolling
/// on brings in what lies to the left.
pub fn mirrored_scroll_offset(offset: Point<Pixels>) -> Point<Pixels> {
    if is_right_to_left_interface() {
        Point::new(-offset.x, offset.y)
    } else {
        offset
    }
}

/// The nodes whose content keeps the physical direction, for one frame.
#[derive(Default)]
pub(super) struct Mirror {
    marked: FxHashSet<LayoutId>,
    /// Whether a node or one of its ancestors is marked, as worked out while
    /// placing it.
    physical: FxHashMap<LayoutId, bool>,
}

impl Mirror {
    pub(super) fn mark(&mut self, id: LayoutId) {
        self.marked.insert(id);
    }

    /// Whether the children of `parent`, placed already, are mirrored.
    fn mirrors_children(&self, parent: LayoutId) -> bool {
        !self.physical.get(&parent).copied().unwrap_or(false) && !self.marked.contains(&parent)
    }

    /// The x of node `id`, `width` wide at `x` in `parent`, a node
    /// `parent_width` wide, in a right-to-left interface: mirrored unless
    /// `parent` is in a physical subtree. Records whether `id` is in one.
    /// Left to right, layout never comes here.
    pub(super) fn place(
        &mut self,
        id: LayoutId,
        parent: LayoutId,
        x: f32,
        width: f32,
        parent_width: f32,
    ) -> f32 {
        let mirrored = self.mirrors_children(parent);
        self.physical
            .insert(id, !mirrored || self.marked.contains(&id));
        if mirrored { parent_width - x - width } else { x }
    }

    pub(super) fn clear(&mut self) {
        self.marked.clear();
        self.physical.clear();
    }
}

impl super::TaffyLayoutEngine {
    /// Keeps what node `id` holds in the physical direction (see the module).
    pub fn keep_physical(&mut self, id: LayoutId) {
        self.mirror.mark(id);
    }
}
