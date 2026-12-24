//! A touchpad over the plots: a sideways swipe pans the window with the
//! fingers, and a pinch zooms about its centre. Both follow the fingers as
//! they move, without easing; the wheel keeps zooming, and with Shift panning.

/// The factor a pinch's `delta` scales the window's span by: the fingers
/// spreading by a tenth (0.1) show a tenth more detail.
pub(super) fn pinch_factor(delta: f32) -> f64 {
    1. / (1. + f64::from(delta)).max(0.01)
}

/// How far a swipe of `dx` pixels across a plot `width` pixels wide moves a
/// window `span` long: the time under the fingers stays under them.
pub(super) fn swipe_pan(dx: f32, width: f32, span: i64) -> i64 {
    -(span as f64 * f64::from(dx) / f64::from(width.max(1.))).round() as i64
}

#[cfg(test)]
mod tests {
    use super::{pinch_factor, swipe_pan};

    #[test]
    fn spreading_the_fingers_narrows_the_span() {
        assert!(pinch_factor(0.1) < 1.);
        assert!((pinch_factor(0.25) - 0.8).abs() < 1e-9);
        assert!(pinch_factor(-0.2) > 1.);
        assert_eq!(pinch_factor(0.), 1.);
    }

    #[test]
    fn pinching_out_then_back_returns_the_span() {
        let delta = 0.2_f32;
        // Back by the same proportion: (1 + d)(1 + d') = 1.
        let back = 1. / (1. + f64::from(delta)) - 1.;
        let both = pinch_factor(delta) * pinch_factor(back as f32);
        assert!((both - 1.).abs() < 1e-6);
    }

    #[test]
    fn a_pinch_collapsing_the_fingers_stays_finite() {
        assert!(pinch_factor(-1.).is_finite());
        assert!(pinch_factor(-5.).is_finite());
    }

    #[test]
    fn a_swipe_moves_the_window_by_the_time_it_covers() {
        // A swipe across a quarter of the plot moves a quarter of the span,
        // toward the past when the fingers move right.
        assert_eq!(swipe_pan(100., 400., 60_000), -15_000);
        assert_eq!(swipe_pan(-100., 400., 60_000), 15_000);
        assert_eq!(swipe_pan(0., 400., 60_000), 0);
    }

    #[test]
    fn a_plot_without_width_does_not_divide_by_zero() {
        assert_eq!(swipe_pan(10., 0., 1_000), -10_000);
    }
}
