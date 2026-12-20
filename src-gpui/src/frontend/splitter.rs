//! The shared look of the splitters between panes: an accent highlight line
//! along the splitter on hover, drag or focus, and a brighter neutral pill
//! grip in its middle that stays visible and distinct from the line.

use super::*;

/// The thickness of the accent highlight line along a splitter.
pub(in crate::frontend) const LINE_THICKNESS: f32 = 2.;
/// The thickness of the pill grip across a splitter.
pub(in crate::frontend) const GRIP_THICKNESS: f32 = 3.;
/// The length of the pill grip along a splitter.
pub(in crate::frontend) const GRIP_LENGTH: f32 = 32.;

/// The grip's neutral colour: brighter than the card stroke so it reads
/// against the gap, while staying distinct from the accent line.
fn grip_color(p: &Palette) -> Hsla {
    p.ink.opacity(if p.dark { 0.5 } else { 0.32 })
}

/// The accent highlight line of a splitter, shown when `shown` or while the
/// splitter's `group` is hovered.
pub(in crate::frontend) fn line(
    p: &Palette,
    vertical: bool,
    shown: bool,
    group: SharedString,
) -> AnyElement {
    let line = if vertical {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(0.5))
            .ml(px(-LINE_THICKNESS / 2.))
            .w(px(LINE_THICKNESS))
            .rounded(px(1.))
            .bg(p.accent)
    } else {
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(relative(0.5))
            .mt(px(-LINE_THICKNESS / 2.))
            .h(px(LINE_THICKNESS))
            .rounded(px(1.))
            .bg(p.accent)
    };
    if shown {
        line.opacity(1.).into_any_element()
    } else {
        line.opacity(0.)
            .group_hover(group, move |style| style.opacity(1.))
            .into_any_element()
    }
}

/// The pill grip in the middle of a splitter: always visible, neutral, and
/// a little brighter while the splitter's `group` is hovered or it is `shown`.
pub(in crate::frontend) fn grip(
    p: &Palette,
    vertical: bool,
    shown: bool,
    group: SharedString,
) -> AnyElement {
    let grip = if vertical {
        div()
            .absolute()
            .top(relative(0.5))
            .mt(px(-GRIP_LENGTH / 2.))
            .left(relative(0.5))
            .ml(px(-GRIP_THICKNESS / 2.))
            .w(px(GRIP_THICKNESS))
            .h(px(GRIP_LENGTH))
            .rounded_full()
    } else {
        div()
            .absolute()
            .left(relative(0.5))
            .ml(px(-GRIP_LENGTH / 2.))
            .top(relative(0.5))
            .mt(px(-GRIP_THICKNESS / 2.))
            .w(px(GRIP_LENGTH))
            .h(px(GRIP_THICKNESS))
            .rounded_full()
    }
    .bg(grip_color(p));
    if shown {
        grip.opacity(1.).into_any_element()
    } else {
        grip.opacity(0.9)
            .group_hover(group, move |style| style.opacity(1.))
            .into_any_element()
    }
}
