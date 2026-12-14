//! Argus patch: a uniform list's sides in a right-to-left interface.
//!
//! The list places its rows itself rather than through layout, so in a box
//! layout mirrored (`Window::mirrors_box`) they take its sides the way layout
//! mirrors a `Div`'s (`crate::style`'s `argus_mirror`): a start padding or
//! border lands on the right, and the rows line up with a mirrored header.
use crate::{Edges, LayoutId, Pixels, Window};

/// Swaps the left and right of `border` and `padding` when the list laid out
/// as `layout_id` is mirrored as a box.
pub(super) fn mirror_insets(
    window: &Window,
    layout_id: LayoutId,
    border: &mut Edges<Pixels>,
    padding: &mut Edges<Pixels>,
) {
    if window.mirrors_box(layout_id) {
        std::mem::swap(&mut border.left, &mut border.right);
        std::mem::swap(&mut padding.left, &mut padding.right);
    }
}
