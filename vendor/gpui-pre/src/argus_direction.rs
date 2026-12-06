//! Argus patch: the layout direction of the interface.
//!
//! A right-to-left interface (Arabic) mirrors the layout, as CSS `dir="rtl"`
//! does: a row lays its children out from the right, and the left and right
//! of every inset, margin, padding and border, and of text alignment, trade
//! places. The flag is global, set by the application when the language
//! changes; with it off every function here leaves its input as it is.
use crate::{Edges, FlexDirection, TextAlign};
use std::cell::Cell;
use std::fmt::Debug;
use std::sync::atomic::{AtomicBool, Ordering};

static RIGHT_TO_LEFT: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Depth of the `with_left_to_right` scopes the thread is in.
    static LEFT_TO_RIGHT: Cell<u32> = const { Cell::new(0) };
}

/// Sets whether the interface is laid out right to left.
pub fn set_right_to_left(on: bool) {
    RIGHT_TO_LEFT.store(on, Ordering::Relaxed);
}

/// Whether the interface is laid out right to left here: in a right-to-left
/// interface, except inside `with_left_to_right`.
pub fn right_to_left() -> bool {
    RIGHT_TO_LEFT.load(Ordering::Relaxed) && LEFT_TO_RIGHT.with(|depth| depth.get() == 0)
}

/// Whether text with right-to-left letters is shaped in a right-to-left
/// paragraph: in a right-to-left interface, in every scope, so that a line
/// has the one layout whatever it is drawn in (lines are cached by text).
pub fn text_right_to_left() -> bool {
    RIGHT_TO_LEFT.load(Ordering::Relaxed)
}

/// Runs `f` with the layout left to right, for what a right-to-left
/// interface does not mirror: time runs rightward in a chart, as do the
/// digits of a number. Layout, prepaint and paint of the subtree each run in
/// such a scope, since each reads the direction as it goes.
pub fn with_left_to_right<R>(f: impl FnOnce() -> R) -> R {
    struct Leave;
    impl Drop for Leave {
        fn drop(&mut self) {
            LEFT_TO_RIGHT.with(|depth| depth.set(depth.get() - 1));
        }
    }
    LEFT_TO_RIGHT.with(|depth| depth.set(depth.get() + 1));
    let _leave = Leave;
    f()
}

/// `edges` with the left and right sides swapped in a right-to-left layout.
pub(crate) fn mirrored<T: Clone + Debug + Default + PartialEq>(edges: &Edges<T>) -> Edges<T> {
    if right_to_left() {
        Edges {
            top: edges.top.clone(),
            right: edges.left.clone(),
            bottom: edges.bottom.clone(),
            left: edges.right.clone(),
        }
    } else {
        edges.clone()
    }
}

/// `direction` with a row's start and end swapped in a right-to-left layout.
pub(crate) fn flex_direction(direction: FlexDirection) -> FlexDirection {
    match (right_to_left(), direction) {
        (true, FlexDirection::Row) => FlexDirection::RowReverse,
        (true, FlexDirection::RowReverse) => FlexDirection::Row,
        _ => direction,
    }
}

/// `align` with left and right swapped in a right-to-left layout.
pub(crate) fn text_align(align: TextAlign) -> TextAlign {
    match (right_to_left(), align) {
        (true, TextAlign::Left) => TextAlign::Right,
        (true, TextAlign::Right) => TextAlign::Left,
        _ => align,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_swap_sides_only_in_a_right_to_left_layout() {
        let edges = Edges {
            top: 1,
            right: 2,
            bottom: 3,
            left: 4,
        };
        assert_eq!(mirrored(&edges), edges);
        set_right_to_left(true);
        let swapped = mirrored(&edges);
        let inside = with_left_to_right(|| mirrored(&edges));
        set_right_to_left(false);
        assert_eq!(inside, edges);
        assert_eq!(
            (swapped.top, swapped.right, swapped.bottom, swapped.left),
            (1, 4, 3, 2)
        );
    }
}
