//! Wheel glides of the vendored GPUI (`smooth_scroll` in its div.rs): their
//! curves, and glides at a fractional scale factor, where a scroller's far
//! edge can lie between device pixels and snapping can fall on either side
//! of the limit.
use gpui_test::{
    AppContext, Context, InteractiveElement, IntoElement, Modifiers, ParentElement, Render,
    ScrollDelta, ScrollEvent, ScrollHandle, ScrollSource, StatefulInteractiveElement, Styled,
    TestAppContext, TouchPhase, UniformListScrollHandle, VisualTestContext, Window, div, point, px,
    smooth_scroll::{self, WheelCurve},
    uniform_list,
};
use std::time::{Duration, Instant};

/// Past the longest glide of the curve new glides take, with a margin for
/// the frame that lands it.
fn past_longest() -> Duration {
    smooth_scroll::curve().longest() + Duration::from_millis(50)
}

#[test]
fn impulse_durations_grow_with_the_distance_from_200_to_500_ms() {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
    assert!(close(WheelCurve::Impulse.duration(100.), 0.2));
    assert!(close(WheelCurve::Impulse.duration(200.), 0.3));
    assert!(close(WheelCurve::Impulse.duration(-300.), 0.45));
    assert!(close(WheelCurve::Impulse.duration(1000.), 0.5));
    assert_eq!(WheelCurve::Impulse.longest(), Duration::from_millis(500));
    assert_eq!(smooth_scroll::curve(), WheelCurve::Impulse);
}

#[test]
fn ease_in_out_durations_follow_chromium_inverse_delta() {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
    assert!(close(WheelCurve::EaseInOut.duration(100.), 0.2));
    assert!(close(WheelCurve::EaseInOut.duration(-120.), 0.2));
    assert!(close(WheelCurve::EaseInOut.duration(300.), 0.15));
    assert!(close(WheelCurve::EaseInOut.duration(900.), 0.1));
    assert_eq!(WheelCurve::EaseInOut.longest(), Duration::from_millis(200));
}

#[test]
fn both_curves_rise_monotonically_from_zero_to_one_at_any_slope() {
    for (curve, slopes) in [
        (
            WheelCurve::Impulse,
            &[0., 0.5, 1., 2., 3.9, 4., 4.1, 8., 50., 1000., 1e6][..],
        ),
        (
            WheelCurve::EaseInOut,
            &[0., 0.5, 1., 2., 1. / 0.42, 10.][..],
        ),
    ] {
        for &slope in slopes {
            assert!(curve.ease(slope, 0.).0.abs() < 1e-4, "{curve:?} at {slope}");
            assert!(
                (curve.ease(slope, 1.).0 - 1.).abs() < 1e-4,
                "{curve:?} at {slope}"
            );
            let mut prev = 0f32;
            for step in 0..=200 {
                let x = step as f32 / 200.;
                let (y, dy_dx) = curve.ease(slope, x);
                assert!(
                    y + 1e-4 >= prev && y <= 1. + 1e-4,
                    "{curve:?} went back or past its end: y={y} after {prev} at x={x}, slope={slope}"
                );
                assert!(
                    dy_dx >= -1e-3,
                    "{curve:?} has a negative slope {dy_dx} at x={x}, slope={slope}"
                );
                prev = y;
            }
        }
    }
}

#[test]
fn curves_start_at_the_velocity_they_carry() {
    // A retargeted glide keeps its speed: the curve starts at that slope.
    for slope in [0., 2., 8.] {
        let (_, start) = WheelCurve::Impulse.ease(slope, 0.);
        assert!(
            (start - slope).abs() < 1e-2,
            "impulse starts at {start}, not {slope}"
        );
    }
    let (_, start) = WheelCurve::EaseInOut.ease(2., 0.);
    assert!((start - 2.).abs() < 1e-2);
    // Ease-in-out is CSS's: halfway at half time.
    assert!((WheelCurve::EaseInOut.ease(0., 0.5).0 - 0.5).abs() < 1e-4);
}

#[test]
fn the_impulse_curve_covers_most_of_a_notch_in_its_first_quarter() {
    // A notch from rest: more than half of it at a quarter of its time, where
    // ease-in-out has gone a tenth; most of the rest coasts.
    assert!(WheelCurve::Impulse.ease(0., 0.25).0 > 0.55);
    assert!(WheelCurve::EaseInOut.ease(0., 0.25).0 < 0.15);
    assert!(WheelCurve::Impulse.ease(0., 0.5).0 > 0.85);
}

/// A 50 px box with content specified in device pixels at 1.5x.
struct Tall {
    scroll: ScrollHandle,
    content_pixels: f32,
}
impl Render for Tall {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .id("list")
                .h(px(50.))
                .w(px(100.))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(div().w_full().h(px(self.content_pixels / 1.5))),
        )
    }
}

#[test]
fn a_wheel_glide_leaves_a_bottom_edge_between_device_pixels() {
    let mut cx = TestAppContext::single();
    let scroll = ScrollHandle::new();
    let window = cx.add_window({
        let scroll = scroll.clone();
        |_, _| Tall {
            scroll,
            content_pixels: 254.,
        }
    });
    let frame = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    };
    cx.update_window(window.into(), |_, window, _| window.set_scale_factor(1.5))
        .unwrap();
    frame(&mut cx);
    let max = scroll.max_offset().y;
    assert!(
        (f32::from(max) * 1.5).fract().abs() > 1e-3,
        "the bottom edge {max:?} lies on a device pixel; the case needs one between them"
    );
    scroll.set_offset(point(px(0.), -max));
    frame(&mut cx);
    assert_eq!(scroll.offset().y, -max);

    // A notch up, through the scroller's own wheel listener. Its first steps
    // barely move and snap past the edge; they must not end the glide.
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.simulate_event(ScrollEvent {
        position: point(px(50.), px(25.)),
        delta: ScrollDelta::Lines(point(0., 3.)),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    for _ in 0..3 {
        frame(&mut cx);
        assert!(scroll.offset().y >= -max, "a step went past the edge");
    }
    // Past the longest glide, the last step lands on the target.
    std::thread::sleep(past_longest());
    frame(&mut cx);
    let target = -max + px(100.);
    assert!(
        (scroll.offset().y - target).abs() < px(1.),
        "the glide up from the bottom stopped at {:?}, not near {target:?}",
        scroll.offset().y
    );
}

#[test]
fn a_glide_reaches_the_edge_even_when_snapping_would_stop_short() {
    let mut cx = TestAppContext::single();
    let scroll = ScrollHandle::new();
    let window = cx.add_window({
        let scroll = scroll.clone();
        |_, _| Tall {
            scroll,
            content_pixels: 253.,
        }
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.set_scale_factor(1.5);
        window.refresh();
        window.draw(cx).clear(cx);
        let end = -scroll.max_offset().y;
        assert!(window.pixel_snap(end) > end);
        assert!(scroll.scroll_by_lines(point(0., -30.)));
        window.refresh();
        window.draw(cx).clear(cx);
        std::thread::sleep(past_longest());
        window.refresh();
        window.draw(cx).clear(cx);
        assert_eq!(scroll.offset().y, end);
        // The next notch can now go to the surrounding scroller.
        assert!(!scroll.scroll_by_lines(point(0., -3.)));
    })
    .unwrap();
}

/// A box `height` px tall over 2000 px of content.
struct Page {
    scroll: ScrollHandle,
    height: f32,
}
impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .id("page")
                .h(px(self.height))
                .w(px(100.))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(div().w_full().h(px(2000.))),
        )
    }
}

/// Wheel notches over a [`Page`] at a scale factor, each glide run to its end.
struct Paging {
    cx: TestAppContext,
    window: gpui_test::WindowHandle<Page>,
    scroll: ScrollHandle,
}
impl Paging {
    fn new(height: f32, scale_factor: f32) -> Self {
        let mut cx = TestAppContext::single();
        let scroll = ScrollHandle::new();
        let window = cx.add_window({
            let scroll = scroll.clone();
            move |_, _| Page { scroll, height }
        });
        cx.update_window(window.into(), |_, window, _| {
            window.set_scale_factor(scale_factor)
        })
        .unwrap();
        let mut paging = Self { cx, window, scroll };
        paging.settle();
        paging
    }

    /// Two frames: the first starts a glide, the second, past the longest
    /// one, lands it.
    fn settle(&mut self) {
        for wait in [Duration::ZERO, past_longest()] {
            std::thread::sleep(wait);
            self.frame();
        }
    }

    fn frame(&mut self) {
        self.cx
            .update_window(self.window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
    }

    fn notch(&mut self, pages: f32) -> f32 {
        let mut visual = VisualTestContext::from_window(self.window.into(), &self.cx);
        visual.simulate_event(ScrollEvent {
            position: point(px(50.), px(50.)),
            delta: ScrollDelta::Pages(point(0., pages)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        self.settle();
        f32::from(self.scroll.offset().y)
    }
}

/// Issue 256: under "one screen at a time" a notch jumped to the end.
#[test]
fn a_page_notch_glides_by_most_of_the_scrollers_height() {
    let mut paging = Paging::new(200., 1.);
    // 87.5% of the box, as Chromium pages.
    assert_eq!(paging.notch(-1.), -175.);
    assert_eq!(paging.notch(-2.), -525.);
    assert_eq!(paging.notch(3.), 0.);

    // A scroller driven through its handle (the tables) pages by its own size.
    let scroll = paging.scroll.clone();
    paging
        .cx
        .update_window(paging.window.into(), |_, window, _| {
            assert!(scroll.scroll_by_pages(point(0., -1.), window.scale_factor()));
        })
        .unwrap();
    paging.settle();
    assert_eq!(scroll.offset().y, px(-175.));
}

/// A notch from rest moves most of its 100 px within a quarter of its
/// 200 ms, then coasts the rest of the way.
#[test]
fn a_notch_moves_most_of_the_way_first_and_coasts_to_its_target() {
    let mut paging = Paging::new(200., 1.);
    let scroll = paging.scroll.clone();
    let start = Instant::now();
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    std::thread::sleep(Duration::from_millis(50));
    paging.frame();
    let moved = -f32::from(scroll.offset().y);
    // Later frames only add to it: at a quarter the curve is at 57.5 px.
    assert!(moved >= 55., "a quarter into the notch it moved {moved} px");
    if start.elapsed() < Duration::from_millis(150) {
        assert!(moved < 100., "the notch ended without a tail");
    }
    paging.settle();
    assert_eq!(scroll.offset().y, px(-100.));
}

/// Reduced motion: glides that start after the curve changes take the
/// ease-in-out curve, which has barely moved a quarter of the way in.
#[test]
fn glides_take_the_curve_set_when_they_start() {
    smooth_scroll::set_curve(WheelCurve::EaseInOut);
    let mut paging = Paging::new(200., 1.);
    let scroll = paging.scroll.clone();
    assert!(scroll.scroll_by_lines(point(0., -3.)));
    paging.frame();
    let start = Instant::now();
    std::thread::sleep(Duration::from_millis(30));
    paging.frame();
    if start.elapsed() < Duration::from_millis(45) {
        let moved = -f32::from(scroll.offset().y);
        assert!(
            moved < 30.,
            "ease-in-out moved {moved} px in its first fifth"
        );
    }
    paging.settle();
    assert_eq!(scroll.offset().y, px(-100.));
    smooth_scroll::set_curve(WheelCurve::Impulse);
}

/// At 125 % a page of a box 251 device pixels tall (219.625 of them) is cut
/// to 219: a glide lands on whole device pixels, and two pages back up from
/// two pages down stopped a device pixel short of the top.
#[test]
fn paging_down_and_back_up_returns_to_the_top_at_a_fractional_scale() {
    let mut paging = Paging::new(251. / 1.25, 1.25);
    paging.notch(-1.);
    let down = paging.notch(-1.);
    assert!(
        (down + 2. * 219. / 1.25).abs() < 1e-3,
        "two pages down: {down}"
    );
    assert_eq!(paging.notch(2.), 0.);
}

#[test]
fn a_page_counts_as_the_default_notch_where_the_extent_is_unknown() {
    let pages = ScrollDelta::Pages(point(0., -1.));
    assert!(!pages.precise());
    assert_eq!(pages.pixel_delta(px(20.)), point(px(0.), px(-60.)));
    assert_eq!(
        pages.pixel_delta_in(px(20.), gpui_test::size(px(300.), px(400.)), 1.),
        point(px(0.), px(-350.))
    );
    let summed = ScrollDelta::Pages(point(0., -1.)).coalesce(pages);
    assert!(matches!(summed, ScrollDelta::Pages(p) if p.y == -2.));
}

#[test]
fn uniform_list_uses_the_scroll_handles_bottom_edge() {
    struct Rows(UniformListScrollHandle);
    impl Render for Rows {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                uniform_list("rows", 12, |range, _, _| {
                    range.map(|_| div().h(px(30.))).collect()
                })
                .track_scroll(&self.0)
                .w(px(100.))
                .h(px(398. / 1.5)),
            )
        }
    }

    let mut cx = TestAppContext::single();
    let rows = UniformListScrollHandle::new();
    let scroll = rows.0.borrow().base_handle.clone();
    let window = cx.add_window(|_, _| Rows(rows.clone()));
    cx.update_window(window.into(), |_, window, cx| {
        window.set_scale_factor(1.5);
        // The last row and the scrollbar must agree where a glide starts.
        scroll.scroll_to_bottom();
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(scroll.max_offset().y > px(90.));
        assert_eq!(scroll.offset().y, -scroll.max_offset().y);
        assert_eq!(rows.is_scrolled_to_end(), Some(true));
    })
    .unwrap();
}

#[test]
fn reversing_during_fast_downward_glide_moves_up_immediately_without_whip() {
    let mut cx = TestAppContext::single();
    let scroll = ScrollHandle::new();
    let window = cx.add_window({
        let scroll = scroll.clone();
        |_, _| Tall {
            scroll,
            content_pixels: 30_000.,
        }
    });
    let frame = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    };
    cx.update_window(window.into(), |_, window, _| window.set_scale_factor(1.25))
        .unwrap();
    frame(&mut cx);

    // Build up high downward velocity and unconsumed target wind-up.
    for _ in 0..8 {
        for _ in 0..4 {
            assert!(scroll.scroll_by_lines(point(0., -3.)));
        }
        std::thread::sleep(std::time::Duration::from_millis(6));
        frame(&mut cx);
    }
    let at_turn = scroll.offset().y;
    let windup_before = scroll.wheel_target().y;
    assert!(
        windup_before < at_turn - px(500.),
        "expected unconsumed downward travel: offset={at_turn:?}, target={windup_before:?}"
    );

    // Reverse upward mid-flight: unconsumed downward wind-up is dropped immediately,
    // and every subsequent frame moves strictly upward without whipping downward.
    assert!(scroll.scroll_by_lines(point(0., 3.)));
    let reversed_target = scroll.wheel_target().y;
    assert!(
        reversed_target > at_turn,
        "reversal target {reversed_target:?} did not move above {at_turn:?}"
    );
    let mut prev = at_turn;
    for _ in 0..12 {
        std::thread::sleep(std::time::Duration::from_millis(6));
        frame(&mut cx);
        let y = scroll.offset().y;
        assert!(
            y >= prev - px(0.01) && y <= reversed_target + px(1.),
            "reversal whipped or overshot: prev={prev:?}, now={y:?}, target={reversed_target:?}"
        );
        prev = y;
    }
}

#[test]
fn div_wheel_reversal_mid_glide_discards_windup_and_stays_monotonic() {
    let mut cx = TestAppContext::single();
    let scroll = ScrollHandle::new();
    let window = cx.add_window({
        let scroll = scroll.clone();
        |_, _| Tall {
            scroll,
            content_pixels: 30_000.,
        }
    });
    let frame = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    };
    frame(&mut cx);
    // From the middle: the reversed notch must not run into the top, which
    // a curve that starts slowly from rest leaves close by.
    scroll.set_offset(point(px(0.), px(-10_000.)));
    frame(&mut cx);
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    for _ in 0..6 {
        for _ in 0..3 {
            visual.simulate_event(ScrollEvent {
                position: point(px(50.), px(25.)),
                delta: ScrollDelta::Lines(point(0., -3.)),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                source: ScrollSource::Pointer,
            });
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
        frame(&mut cx);
    }
    let at_turn = scroll.offset().y;
    assert!(scroll.wheel_target().y < at_turn - px(300.));

    // Input can arrive between paints. The last frame is still on screen.
    std::thread::sleep(std::time::Duration::from_millis(20));
    visual.simulate_event(ScrollEvent {
        position: point(px(50.), px(25.)),
        delta: ScrollDelta::Lines(point(0., 3.)),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    let target = scroll.wheel_target().y;
    assert!(
        (target - at_turn - px(100.)).abs() < px(0.01),
        "reversed notch did not start at the last paint: offset={at_turn:?}, target={target:?}"
    );
    let mut prev = at_turn;
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(8));
        frame(&mut cx);
        let y = scroll.offset().y;
        assert!(
            y >= prev - px(0.01) && y <= target + px(1.),
            "div wheel reversal moved backwards or overshot: prev={prev:?}, now={y:?}, target={target:?}"
        );
        prev = y;
    }
}
