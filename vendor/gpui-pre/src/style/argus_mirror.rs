//! Argus patch: the sides of a box in a right-to-left interface.
//!
//! Layout mirrors the interface there (`crate::taffy`'s `argus_mirror`): the
//! room a box keeps for its left border or padding ends up on its right. Its
//! borders and rounded corners are painted on the side its room went to.
use crate::{Corners, Edges, Pixels, is_right_to_left_interface};

/// `corners` with left and right swapped in a right-to-left interface.
pub(super) fn corners(corners: Corners<Pixels>) -> Corners<Pixels> {
    if !is_right_to_left_interface() {
        return corners;
    }
    Corners {
        top_left: corners.top_right,
        top_right: corners.top_left,
        bottom_right: corners.bottom_left,
        bottom_left: corners.bottom_right,
    }
}

/// `edges` with left and right swapped in a right-to-left interface.
pub(super) fn edges(edges: Edges<Pixels>) -> Edges<Pixels> {
    if !is_right_to_left_interface() {
        return edges;
    }
    Edges {
        left: edges.right,
        right: edges.left,
        ..edges
    }
}
