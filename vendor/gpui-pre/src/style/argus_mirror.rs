//! Argus patch: the sides of a box in a right-to-left interface.
//!
//! Layout mirrors the interface there (`crate::taffy`'s `argus_mirror`): the
//! room a box keeps for its left border or padding ends up on its right. Its
//! borders, rounded corners and the clip inside its border go on the side its
//! room went to. A box in a part laid out left to right
//! (`Window::keep_physical_layout`) keeps its sides.
use crate::{Corners, Edges, Pixels};

/// `corners` with left and right swapped when the box is `mirrored`.
pub(super) fn corners(corners: Corners<Pixels>, mirrored: bool) -> Corners<Pixels> {
    if !mirrored {
        return corners;
    }
    Corners {
        top_left: corners.top_right,
        top_right: corners.top_left,
        bottom_right: corners.bottom_left,
        bottom_left: corners.bottom_right,
    }
}

/// `edges` with left and right swapped when the box is `mirrored`.
pub(super) fn edges(edges: Edges<Pixels>, mirrored: bool) -> Edges<Pixels> {
    if !mirrored {
        return edges;
    }
    Edges {
        left: edges.right,
        right: edges.left,
        ..edges
    }
}
