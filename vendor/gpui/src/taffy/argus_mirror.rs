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
use crate::is_right_to_left_interface;
use gpui_util::collections::{FxHashMap, FxHashSet};

/// The nodes whose content keeps the physical direction, for one frame.
#[derive(Default)]
pub(super) struct Mirror {
    marked: FxHashSet<LayoutId>,
    /// Whether a node or one of its ancestors is marked, as worked out while
    /// placing it.
    physical: FxHashMap<LayoutId, bool>,
    /// The nodes their parent placed as they are, inside a physical part.
    kept: FxHashSet<LayoutId>,
}

impl Mirror {
    pub(super) fn mark(&mut self, id: LayoutId) {
        self.marked.insert(id);
    }

    /// Whether the children of `parent`, placed already, are mirrored.
    pub(super) fn mirrors_children(&self, parent: LayoutId) -> bool {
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
        if !mirrored {
            self.kept.insert(id);
        }
        self.physical
            .insert(id, !mirrored || self.marked.contains(&id));
        if mirrored {
            parent_width - x - width
        } else {
            x
        }
    }

    pub(super) fn clear(&mut self) {
        self.marked.clear();
        self.physical.clear();
        self.kept.clear();
    }
}

impl super::TaffyLayoutEngine {
    /// Keeps what node `id` holds in the physical direction (see the module).
    pub fn keep_physical(&mut self, id: LayoutId) {
        self.mirror.mark(id);
    }

    /// Whether the children of node `id`, placed already, are mirrored: a
    /// scrolled container overflows to the left then, and scrolling brings in
    /// what lies there.
    pub fn mirrors_children(&self, id: LayoutId) -> bool {
        is_right_to_left_interface() && self.mirror.mirrors_children(id)
    }

    /// Whether node `id`, placed already, is itself mirrored, as a box: a
    /// root or a node placed by a mirrored parent, its own content laid out
    /// left to right or not. Its left and right borders swap then.
    pub fn mirrors_box(&self, id: LayoutId) -> bool {
        is_right_to_left_interface() && !self.mirror.kept.contains(&id)
    }
}
