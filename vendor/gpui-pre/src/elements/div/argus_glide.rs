//! Argus patch: wheel glides driven through a scroll handle.
use super::*;
use crate::ScrollDelta;

impl ScrollHandle {
    /// Argus patch: whether the scrolled children are mirrored (a
    /// right-to-left interface outside a physical part). The offset is then
    /// logical: it grows negative as the content moves right, bringing in
    /// what overflows to the left, and child bounds are where the children
    /// lie unscrolled, mirrored.
    pub fn is_mirrored(&self) -> bool {
        self.0.borrow().mirrored
    }

    /// Argus patch: scrolls by wheel lines as a notch does, gliding toward the
    /// target (see `smooth_scroll`). Returns whether the target moved; the
    /// caller notifies the view that paints the scrolled element.
    pub fn scroll_by_lines(&self, lines: Point<f32>) -> bool {
        let delta = point(
            px(lines.x * smooth_scroll::PIXELS_PER_LINE),
            px(lines.y * smooth_scroll::PIXELS_PER_LINE),
        );
        self.glide_by(delta)
    }

    /// Argus patch: scrolls by pages of the scroller as a notch does under
    /// a wheel set to scroll one screen at a time, gliding like
    /// [`Self::scroll_by_lines`]. A page is the scroller's size when last
    /// painted, at the window's `scale_factor` (see [`ScrollDelta::pixel_delta_in`]).
    pub fn scroll_by_pages(&self, pages: Point<f32>, scale_factor: f32) -> bool {
        let delta =
            ScrollDelta::Pages(pages).pixel_delta_in(px(0.), self.bounds().size, scale_factor);
        self.glide_by(delta)
    }

    fn glide_by(&self, delta: Point<Pixels>) -> bool {
        let state = self.0.borrow();
        let max = state.max_offset;
        let key = Rc::as_ptr(&state.offset) as usize;
        let current = *state.offset.borrow();
        let clamp = |p: Point<Pixels>| point(p.x.clamp(-max.x, px(0.)), p.y.clamp(-max.y, px(0.)));
        let target = clamp(smooth_scroll::target(key, current));
        let base = clamp(smooth_scroll::step_from(key, current, delta));
        let to = clamp(base + delta);
        if to == target {
            return false;
        }
        smooth_scroll::glide_to(key, current, to);
        true
    }

    /// Argus patch: glides to an offset, clamped to the scrollable range, with
    /// the wheel's animation. Returns whether the target moved.
    pub fn glide_to(&self, to: Point<Pixels>) -> bool {
        let state = self.0.borrow();
        let max = state.max_offset;
        let key = Rc::as_ptr(&state.offset) as usize;
        let current = *state.offset.borrow();
        let clamp = |p: Point<Pixels>| point(p.x.clamp(-max.x, px(0.)), p.y.clamp(-max.y, px(0.)));
        let target = clamp(smooth_scroll::target(key, current));
        let to = clamp(to);
        if to == target {
            return false;
        }
        smooth_scroll::glide_to(key, current, to);
        true
    }

    /// Argus patch: where the offset is heading: a running glide's target, else the offset.
    pub fn wheel_target(&self) -> Point<Pixels> {
        let state = self.0.borrow();
        let key = Rc::as_ptr(&state.offset) as usize;
        smooth_scroll::target(key, *state.offset.borrow())
    }

    /// Argus patch: ends any running wheel glide where the offset currently sits.
    pub fn cancel_glide(&self) {
        let state = self.0.borrow();
        smooth_scroll::cancel(Rc::as_ptr(&state.offset) as usize);
    }

    /// Argus patch: whether a glide of this handle's offset is running: it
    /// ends during the prepaint that takes its last step, or, when its
    /// scroller is no longer drawn, once it would have ended.
    pub fn gliding(&self) -> bool {
        let state = self.0.borrow();
        smooth_scroll::stepping(Rc::as_ptr(&state.offset) as usize)
    }

    /// Argus patch: from now on, the glides of the scroller tracked by this
    /// handle ask for isolated frames (`Window::request_isolated_animation_frame`):
    /// only the nearest cached view around the scroller is drawn again, and
    /// the cached views around that one replay. Whatever reads the offset
    /// outside that view while rendering or painting must then ask for its
    /// own frames while the handle glides (see [`Self::gliding`]).
    pub fn isolate_glides(&self) {
        smooth_scroll::isolate(&self.0.borrow().offset);
    }
}
