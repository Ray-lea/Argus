//! The shared look of the splitters between panes: an accent highlight line
//! along the splitter on hover, drag or focus, and a brighter neutral pill
//! grip in its middle that stays visible and distinct from the line.
//!
//! Each splitter site passes a [`Style`] that overrides the defaults, because
//! the original hand-written splitters differed in small but meaningful ways:
//! a 3 px rightward offset at the nav rail, a left-edge grip in details,
//! the GPU share line shifted 8 px down in its 18 px handle, and so on.

use super::*;

/// Default thickness of the accent highlight line along a splitter.
const DEFAULT_LINE_THICKNESS: f32 = 2.;
/// Default thickness of the pill grip across a splitter.
const DEFAULT_GRIP_THICKNESS: f32 = 3.;
/// Default length of the pill grip along a splitter.
const DEFAULT_GRIP_LENGTH: f32 = 32.;

/// Per-site overrides for the splitter line and grip. All fields have a
/// sensible default, so callers only need to specify what deviates from the
/// common 2 px accent line + 3 × 32 neutral pill.
#[derive(Clone, Copy)]
pub(in crate::frontend) struct Style {
    /// Extra pixel shift of the line from the container's centre.
    /// Positive = right (vertical splitters) or down (horizontal splitters).
    pub line_offset: f32,
    /// Extra pixel shift of the grip from the container's centre.
    pub grip_offset: f32,
    /// Places the grip at this (centre y, centre x) offset in pixels from the
    /// container's top-left instead of centring it, for grips that must stay
    /// clear of a neighbouring handle.
    pub grip_at: Option<(f32, f32)>,
    /// Line thickness. Default 2.
    pub line_thickness: f32,
    /// Grip thickness (across the splitter). Default 3.
    pub grip_thickness: f32,
    /// Grip length (along the splitter). Default 32.
    pub grip_length: f32,
    /// Override grip colour; None uses the neutral default.
    pub grip_color: Option<Hsla>,
    /// Grip opacity when not hovered/dragged. Default 0.9.
    pub grip_default_opacity: f32,
    /// When true the grip is a rounded pill; false uses a small rounded
    /// rectangle. Default true.
    pub grip_pill: bool,
    /// When true the grip is invisible by default and fades in on group
    /// hover. Default false.
    pub grip_hidden_by_default: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            line_offset: 0.,
            grip_offset: 0.,
            grip_at: None,
            line_thickness: DEFAULT_LINE_THICKNESS,
            grip_thickness: DEFAULT_GRIP_THICKNESS,
            grip_length: DEFAULT_GRIP_LENGTH,
            grip_color: None,
            grip_default_opacity: 0.9,
            grip_pill: true,
            grip_hidden_by_default: false,
        }
    }
}

/// The grip's neutral colour: brighter than the card stroke so it reads
/// against the gap, while staying distinct from the accent line.
fn default_grip_color(p: &Palette) -> Hsla {
    p.ink.opacity(if p.dark { 0.5 } else { 0.32 })
}

/// The accent highlight line of a splitter, shown when `shown` or while the
/// splitter's `group` is hovered.
pub(in crate::frontend) fn line(
    p: &Palette,
    vertical: bool,
    shown: bool,
    group: SharedString,
    style: Style,
) -> AnyElement {
    let half = style.line_thickness / 2.;
    let line = if vertical {
        // A vertical splitter runs top-to-bottom; the accent line also
        // runs top-to-bottom and sits at a horizontal offset from the
        // container centre.
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(0.5))
            .ml(px(-half + style.line_offset))
            .w(px(style.line_thickness))
            .rounded(px(1.))
            .bg(p.accent)
    } else {
        // A horizontal splitter runs left-to-right; the accent line also
        // runs left-to-right and sits at a vertical offset from the
        // container centre.
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(relative(0.5))
            .mt(px(-half + style.line_offset))
            .h(px(style.line_thickness))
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

/// The pill grip in the middle of a splitter: always visible (unless
/// `Style::grip_hidden_by_default` says otherwise), neutral, and a little
/// brighter while the splitter's `group` is hovered or it is `shown`.
pub(in crate::frontend) fn grip(
    p: &Palette,
    vertical: bool,
    shown: bool,
    group: SharedString,
    style: Style,
) -> AnyElement {
    let half_t = style.grip_thickness / 2.;
    let half_l = style.grip_length / 2.;
    let bg = style.grip_color.unwrap_or_else(|| default_grip_color(p));
    let radius = if style.grip_pill { px(9999.) } else { px(1.) };

    let grip = if vertical {
        // Vertical splitter: grip is a short bar laid horizontally across
        // the line (thickness = horizontal, length = vertical).
        let bar = div()
            .absolute()
            .w(px(style.grip_thickness))
            .h(px(style.grip_length))
            .rounded(radius)
            .bg(bg);
        if let Some((center_y, center_x)) = style.grip_at {
            bar.top(px(center_y - half_l)).left(px(center_x - half_t))
        } else {
            bar.top(relative(0.5))
                .mt(px(-half_l + style.grip_offset))
                .left(relative(0.5))
                .ml(px(-half_t))
        }
    } else {
        // Horizontal splitter: grip is a short bar laid vertically across
        // the line (thickness = vertical, length = horizontal).
        div()
            .absolute()
            .left(relative(0.5))
            .ml(px(-half_l + style.grip_offset))
            .top(relative(0.5))
            .mt(px(-half_t))
            .w(px(style.grip_length))
            .h(px(style.grip_thickness))
            .rounded(radius)
            .bg(bg)
    };

    if shown {
        grip.opacity(1.).into_any_element()
    } else if style.grip_hidden_by_default {
        grip.opacity(0.)
            .group_hover(group, move |style| style.opacity(1.))
            .into_any_element()
    } else {
        grip.opacity(style.grip_default_opacity)
            .group_hover(group, move |style| style.opacity(1.))
            .into_any_element()
    }
}
