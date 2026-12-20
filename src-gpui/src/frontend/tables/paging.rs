//! Keys that move the selection by a page or to an end glide the list to the
//! row with the wheel's animation, as Edge's page keys glide a page; an
//! arrow's step of one row jumps, as the list does.
use super::*;

/// The list's scroll top (from the content's top) that shows a row `height`
/// tall at `top`, from `scrolled`, in a view `viewport` tall that scrolls as
/// far as `max`: where `UniformListScrollHandle::scroll_to_item` would place
/// it, or `None` when it shows whole already.
pub(super) fn scroll_top_for(
    top: Pixels,
    height: Pixels,
    scrolled: Pixels,
    viewport: Pixels,
    max: Pixels,
    strategy: ScrollStrategy,
) -> Option<Pixels> {
    let bottom = top + height;
    let above = top < scrolled;
    let below = bottom > scrolled + viewport;
    if !above && !below {
        return None;
    }
    let to = match strategy {
        ScrollStrategy::Top => top,
        ScrollStrategy::Bottom => bottom - viewport,
        ScrollStrategy::Center => top + height / 2. - viewport / 2.,
        ScrollStrategy::Nearest if above => top,
        ScrollStrategy::Nearest => bottom - viewport,
    };
    Some(to.clamp(px(0.), max.max(px(0.))))
}

/// Glides `list`, of `rows` rows, so that the row at `index` shows, measured
/// from where a running glide is heading. False when only `scroll_to_item`
/// can place the row exactly: before the list is laid out, or when it was
/// last laid out with another count of rows (`laid`).
pub(super) fn glide_to_row(
    list: &UniformListScrollHandle,
    index: usize,
    rows: usize,
    laid: usize,
    strategy: ScrollStrategy,
) -> bool {
    let (size, base) = {
        let state = list.0.borrow();
        (state.last_item_size, state.base_handle.clone())
    };
    let Some(size) = size else {
        return false;
    };
    if rows == 0 || rows != laid || index >= rows || size.contents.height <= px(0.) {
        return false;
    }
    // Rows are laid out to the device pixel, so at a fractional scale they
    // are not `ROW_HEIGHT` apart exactly (`selected_row_in_view`).
    let height = size.contents.height / rows as f32;
    let heading = base.wheel_target();
    let max = (size.contents.height - size.item.height).max(px(0.));
    if let Some(to) = scroll_top_for(
        height * index as f32,
        height,
        -heading.y,
        size.item.height,
        max,
        strategy,
    ) {
        base.glide_to(point(heading.x, -to));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::scroll_top_for;
    use gpui_kit::gpui::{Pixels, ScrollStrategy, px};

    fn place(top: f32, scrolled: f32, strategy: ScrollStrategy) -> Option<Pixels> {
        // Rows 30 px tall in a 300 px view of a 3000 px list.
        scroll_top_for(
            px(top),
            px(30.),
            px(scrolled),
            px(300.),
            px(2700.),
            strategy,
        )
    }

    #[test]
    fn a_row_in_view_stays_where_it_is() {
        assert_eq!(place(300., 300., ScrollStrategy::Nearest), None);
        assert_eq!(place(570., 300., ScrollStrategy::Bottom), None);
        assert_eq!(place(420., 300., ScrollStrategy::Center), None);
    }

    #[test]
    fn nearest_takes_the_edge_the_row_is_beyond() {
        assert_eq!(place(240., 300., ScrollStrategy::Nearest), Some(px(240.)));
        assert_eq!(place(900., 300., ScrollStrategy::Nearest), Some(px(630.)));
    }

    #[test]
    fn the_strategies_place_a_row_out_of_view() {
        assert_eq!(place(900., 0., ScrollStrategy::Top), Some(px(900.)));
        assert_eq!(place(900., 0., ScrollStrategy::Bottom), Some(px(630.)));
        assert_eq!(place(900., 0., ScrollStrategy::Center), Some(px(765.)));
    }

    #[test]
    fn the_ends_clamp_to_the_scrollable_range() {
        assert_eq!(place(0., 600., ScrollStrategy::Center), Some(px(0.)));
        assert_eq!(place(2970., 0., ScrollStrategy::Top), Some(px(2700.)));
        // A list shorter than its view does not scroll.
        assert_eq!(
            scroll_top_for(
                px(0.),
                px(30.),
                px(10.),
                px(300.),
                px(-5.),
                ScrollStrategy::Top
            ),
            Some(px(0.))
        );
    }
}
